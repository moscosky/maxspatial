use anyhow::{Context, Result};
use rokid_core::{ahrs::MahonyImu, camera_render_quaternion, decode_imu_report, euler, q_conj, q_mul, q_norm, q_rotate, sensor_to_head_relative_quaternion, REPORT_ID_IMU};
use rokid_platform::RokidMax2Hid;
use std::{
    fs::File,
    io::{BufWriter, Write},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn main() -> Result<()> {
    use minifb::{Key, KeyRepeat, Window, WindowOptions};

    const W: usize = 1280;
    const H: usize = 720;
    const CALIBRATION_SECS: f32 = 3.0;

    // Keep all IMU vectors and AHRS state in the sensor's native frame.
    // Convert only the relative quaternion at the renderer boundary.

    fn pixel(buf:&mut [u32],x:i32,y:i32,c:u32) { if x>=0 && y>=0 && (x as usize)<W && (y as usize)<H { buf[y as usize*W+x as usize]=c; } }
    fn line(buf:&mut [u32],mut x0:i32,mut y0:i32,x1:i32,y1:i32,c:u32) {
        let dx=(x1-x0).abs(); let sx=if x0<x1 {1}else{-1}; let dy=-(y1-y0).abs(); let sy=if y0<y1 {1}else{-1}; let mut err=dx+dy;
        loop { pixel(buf,x0,y0,c); if x0==x1 && y0==y1 {break;} let e2=2*err; if e2>=dy {err+=dy;x0+=sx;} if e2<=dx {err+=dx;y0+=sy;} }
    }
    fn text(buf:&mut [u32],x:i32,y:i32,s:&str,c:u32) {
        use font8x8::{UnicodeFonts,BASIC_FONTS};
        let mut cx=x;
        for ch in s.chars() { if let Some(g)=BASIC_FONTS.get(ch) { for (gy,row) in g.iter().enumerate() { for gx in 0..8 { if (*row>>gx)&1==1 { pixel(buf,cx+gx as i32,y+gy as i32,c); } } } } cx+=9; }
    }
    fn project(v:[f32;3])->Option<(i32,i32)> {
        // Head/camera is the coordinate origin (0, 0, 0), looking along +Z.
        // Every point is already expressed relative to the head pivot.
        let depth=v[2];
        if depth < 0.35 { return None; }
        let f=700.0/depth;
        Some(((W as f32*0.5+v[0]*f) as i32,(H as f32*0.5-v[1]*f) as i32))
    }
    fn world_line(buf:&mut [u32],q_view:[f32;4],a:[f32;3],b:[f32;3],color:u32) {
        let va=q_rotate(q_view,a); let vb=q_rotate(q_view,b);
        if let (Some(pa),Some(pb))=(project(va),project(vb)) { line(buf,pa.0,pa.1,pb.0,pb.1,color); }
    }
    fn render(buf:&mut [u32],view_q:[f32;4],angles:[f32;3],rate:f32,distance:f32,scale:f32,calibrated:bool) {
        buf.fill(0x080D16);
        // Head/camera pivot is the origin. The screen is anchored at a fixed
        // world-space position in front of the head along +Z. Applying the
        // inverse head rotation to this head-relative vector makes the screen
        // sweep across the view around the head, not around the screen center.
        let z=distance;
        let hw=2.10*scale; let hh=1.18*scale;
        let corners=[[-hw,-hh,z],[hw,-hh,z],[hw,hh,z],[-hw,hh,z]];
        for i in 0..4 { world_line(buf,view_q,corners[i],corners[(i+1)%4],0x75B8FF); }
        // Inner bezel and center reticle.
        let inset=0.10*scale;
        let inner=[[-hw+inset,-hh+inset,z],[hw-inset,-hh+inset,z],[hw-inset,hh-inset,z],[-hw+inset,hh-inset,z]];
        for i in 0..4 { world_line(buf,view_q,inner[i],inner[(i+1)%4],0x29496D); }
        world_line(buf,view_q,[-0.22,0.0,z],[0.22,0.0,z],0x4C789F);
        world_line(buf,view_q,[0.0,-0.22,z],[0.0,0.22,z],0x4C789F);
        // Screen grid: useful for seeing perspective and anchoring motion.
        for i in -4..=4 {
            let x=hw*i as f32/4.0;
            world_line(buf,view_q,[x,-hh,z],[x,hh,z],0x172B40);
        }
        for i in -2..=2 {
            let y=hh*i as f32/2.0;
            world_line(buf,view_q,[-hw,y,z],[hw,y,z],0x172B40);
        }
        // A horizon and XYZ marker in the anchored screen frame.
        world_line(buf,view_q,[-4.0,-1.7,z+0.4],[4.0,-1.7,z+0.4],0x26374A);
        world_line(buf,view_q,[0.0,0.0,z+0.12],[0.65,0.0,z+0.12],0xFF6B6B);
        world_line(buf,view_q,[0.0,0.0,z+0.12],[0.0,0.65,z+0.12],0x70DDA8);
        world_line(buf,view_q,[0.0,0.0,z+0.12],[0.0,0.0,z+0.65],0x75B8FF);
        text(buf,24,20,"ROKID MAX 2  |  HEAD-CENTERED VIEW TEST",0xE5F0FF);
        text(buf,24,44,if calibrated {"HEAD PIVOT AT ORIGIN - SCREEN WORLD-ANCHORED"} else {"CALIBRATING - KEEP GLASSES STILL"},if calibrated {0x70DDA8}else{0xFFD166});
        text(buf,24,68,&format!("ROLL {:+.1}   PITCH {:+.1}   YAW {:+.1} deg",angles[0],angles[1],angles[2]),0xD6E6FA);
        text(buf,24,92,&format!("RATE {:.0} Hz   DISTANCE {:.1}   SIZE {:.2}x",rate,distance,scale),0x9FB2CA);
        text(buf,24,116,"ANCHOR AXES: X RED   Y GREEN   Z BLUE",0x9FB2CA);
        text(buf,24,140,"HEAD FRAME: X=ROLL  Y=PITCH  Z=YAW (QUAT FRAME MAP)",0x9FB2CA);
        text(buf,24, H as i32-48,"R RECENTER   +/- DISTANCE   [ ] SIZE   ESC QUIT",0xC5D3E5);
        text(buf,24,H as i32-28,"AHRS SENSOR FRAME; RENDER HEAD FRAME; 3DOF ONLY",0x788CA5);
    }

    println!("Rokid Max 2 spatial anchor prototype v0.8.7");
    println!("Shared native-frame AHRS; platform-specific HID transport.");
    println!("Move this window to the Rokid external display. Keep still for 3 seconds.");
    let device = RokidMax2Hid::open()?;
    let mut window=Window::new("Rokid Max 2 - Spatial Anchor Prototype",W,H,WindowOptions::default()).context("creating spatial anchor window")?;
    window.set_target_fps(60);
    let mut buf=vec![0u32;W*H];
    let start=Instant::now(); let mut bytes=[0u8;65];
    let mut calibration=Vec::<[f32;3]>::with_capacity(1500); let mut bias=[0.0f32;3]; let mut calibrated=false;
    let mut filter=MahonyImu::new(1.5,0.0); let mut reference=[1.0,0.0,0.0,0.0];
    let mut prev_ts:Option<u64>=None; let mut rate_clock=Instant::now(); let mut count=0u64; let mut rate=0.0f32;
    let mut distance=3.5f32; let mut scale=1.0f32;

    // Create a unique CSV beside the executable's working directory. The log
    // captures decoded IMU values and the exact orientation used by the renderer.
    let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let log_path = format!("rokid-tracking-v0.9.0-{epoch}.csv");
    let log_file = File::create(&log_path).context("creating tracking CSV")?;
    let mut log = BufWriter::new(log_file);
    writeln!(
        log,
        "elapsed_s,event,device_timestamp_ticks,flags,dt_s,sensor_gyro_x,sensor_gyro_y,sensor_gyro_z,sensor_accel_x,sensor_accel_y,sensor_accel_z,accel_norm,mag_sensor_x,mag_sensor_y,mag_sensor_z,mag_norm,q_sensor_w,q_sensor_x,q_sensor_y,q_sensor_z,q_head_rel_w,q_head_rel_x,q_head_rel_y,q_head_rel_z,head_roll_deg,head_pitch_deg,head_yaw_deg"
    )?;
    log.flush()?;
    println!("Tracking log: {log_path}");

    let mut log_rows_since_flush = 0u32;
    let mut max_abs_roll = 0.0f32;
    let mut max_abs_pitch = 0.0f32;
    let mut max_abs_yaw = 0.0f32;
    while window.is_open() && !window.is_key_down(Key::Escape) {
        for _ in 0..120 {
            let n=match device.read_timeout(&mut bytes,0) { Ok(0)=>break,Ok(n)=>n,Err(_)=>break };
            if n==64 && bytes[0]==REPORT_ID_IMU {
                if let Some(s)=decode_imu_report(&bytes[..n]) {
                    count+=1;
                    if !calibrated {
                        if start.elapsed().as_secs_f32()<CALIBRATION_SECS { calibration.push(s.gyro); }
                        else { if !calibration.is_empty() { for g in &calibration { for i in 0..3 { bias[i]+=g[i]/calibration.len() as f32; } } }
                            calibrated=filter.initialize_from_accel(s.accel); reference=filter.orientation().q;
                            println!("Gyro bias calibrated from {} samples",calibration.len()); }
                    }
                    let mut sample_dt = 0.0f32;
                    let sensor_accel = s.accel;
                    let mut corrected_gyro = s.gyro;
                    if calibrated {
                        corrected_gyro=[s.gyro[0]-bias[0],s.gyro[1]-bias[1],s.gyro[2]-bias[2]];
                        if let Some(prev)=prev_ts {
                            let dt=(s.device_timestamp_ticks.saturating_sub(prev) as f32)*1.0e-9;
                            if dt>0.0001 && dt<0.05 {
                                sample_dt = dt;
                                filter.update(corrected_gyro,sensor_accel,dt);
                            }
                        }
                    }
                    prev_ts=Some(s.device_timestamp_ticks);

                    if calibrated {
                        let current = filter.orientation();
                        let rel_sensor = q_norm(q_mul(q_conj(reference), current.q));
                        let rel_head = sensor_to_head_relative_quaternion(rel_sensor);
                        let a = euler(rel_head);
                        max_abs_roll = max_abs_roll.max(a[0].abs());
                        max_abs_pitch = max_abs_pitch.max(a[1].abs());
                        max_abs_yaw = max_abs_yaw.max(a[2].abs());
                        let accel_norm = (s.accel[0]*s.accel[0] + s.accel[1]*s.accel[1] + s.accel[2]*s.accel[2]).sqrt();
                        let mag_norm = (s.mag[0]*s.mag[0] + s.mag[1]*s.mag[1] + s.mag[2]*s.mag[2]).sqrt();
                        writeln!(
                            log,
                            "{:.6},SAMPLE,{},{},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.8},{:.8},{:.8},{:.8},{:.8},{:.8},{:.8},{:.8},{:.4},{:.4},{:.4}",
                            start.elapsed().as_secs_f64(),
                            s.device_timestamp_ticks,
                            s.flags,
                            sample_dt,
                            corrected_gyro[0], corrected_gyro[1], corrected_gyro[2],
                            sensor_accel[0], sensor_accel[1], sensor_accel[2], accel_norm,
                            s.mag[0], s.mag[1], s.mag[2], mag_norm,
                            current.q[0], current.q[1], current.q[2], current.q[3],
                            rel_head[0], rel_head[1], rel_head[2], rel_head[3],
                            a[0], a[1], a[2]
                        )?;
                        log_rows_since_flush += 1;
                        if log_rows_since_flush >= 100 {
                            log.flush()?;
                            log_rows_since_flush = 0;
                        }
                    }
                }
            }
        }
        if window.is_key_pressed(Key::R,KeyRepeat::No) && calibrated {
            reference=filter.orientation().q;
            let o = filter.orientation();
            writeln!(
                log,
                "{:.6},RECENTER,{},0,{:.7},0,0,0,0,0,0,0,0,0,0,0,{:.8},{:.8},{:.8},{:.8},1,0,0,0,0,0,0",
                start.elapsed().as_secs_f64(),
                prev_ts.unwrap_or(0),
                0.0f32,
                o.q[0], o.q[1], o.q[2], o.q[3]
            )?;
            log.flush()?;
            log_rows_since_flush = 0;
            max_abs_roll = 0.0; max_abs_pitch = 0.0; max_abs_yaw = 0.0;
            println!("Spatial anchor recentered; relative-angle maxima reset.");
        }
        if window.is_key_pressed(Key::Equal,KeyRepeat::No) { distance=(distance-0.25).clamp(1.5,8.0); }
        if window.is_key_pressed(Key::Minus,KeyRepeat::No) { distance=(distance+0.25).clamp(1.5,8.0); }
        if window.is_key_pressed(Key::RightBracket,KeyRepeat::No) { scale=(scale+0.05).clamp(0.5,1.5); }
        if window.is_key_pressed(Key::LeftBracket,KeyRepeat::No) { scale=(scale-0.05).clamp(0.5,1.5); }
        if rate_clock.elapsed()>=Duration::from_secs(1) { rate=count as f32/rate_clock.elapsed().as_secs_f32(); count=0; rate_clock=Instant::now(); }
        // Keep two distinct coordinate frames:
        // - rel_head is used for the displayed semantic Euler labels
        //   (X=roll, Y=pitch, Z=yaw).
        // - rel_sensor is used for camera geometry. Controlled movement tests
        //   show sensor X=pitch (camera X), sensor Y=yaw (camera Y), and
        //   sensor Z=roll (camera Z). Feeding rel_head to the camera would
        //   therefore turn yaw about camera Z, making the screen spin in-plane.
        // The camera render quaternion additionally reverses only the
        // sensor-Z/in-plane-roll Euler component. The head-angle labels and
        // AHRS state remain untouched.
        let current_q = filter.orientation().q;
        let (render_q, head_angles) = if calibrated {
            let rel_sensor = q_norm(q_mul(q_conj(reference), current_q));
            let rel_head = sensor_to_head_relative_quaternion(rel_sensor);
            (camera_render_quaternion(rel_sensor), euler(rel_head))
        } else {
            ([1.0, 0.0, 0.0, 0.0], [0.0; 3])
        };
        render(&mut buf,render_q,head_angles,rate,distance,scale,calibrated);
        window.update_with_buffer(&buf,W,H).context("updating spatial anchor window")?;
    }
    log.flush()?;
    println!("Spatial anchor diagnostic prototype stopped.");
    println!("Tracking CSV saved: {log_path}");
    println!(
        "Maximum relative angles since last recenter: roll {:.2} deg, pitch {:.2} deg, yaw {:.2} deg",
        max_abs_roll, max_abs_pitch, max_abs_yaw
    );
    Ok(())
}
