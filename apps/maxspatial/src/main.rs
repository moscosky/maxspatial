use anyhow::{Context, Result};
use rokid_core::{ahrs::MahonyImu, decode_imu_report, ImuSample, REPORT_ID_IMU};
use rokid_platform::RokidMax2Hid;
use std::{fs::File, io::{BufWriter, Write}, time::{Duration, Instant}};

fn main() -> Result<()> {
    use font8x8::{UnicodeFonts, BASIC_FONTS};
    use minifb::{Key, KeyRepeat, Window, WindowOptions};

    const W: usize = 1000;
    const H: usize = 700;
    const CALIBRATION_SECS: f32 = 3.0;

    fn norm3(v: [f32;3]) -> f32 { (v[0]*v[0]+v[1]*v[1]+v[2]*v[2]).sqrt() }
    fn mean3(v: &[[f32;3]]) -> [f32;3] {
        if v.is_empty() { return [0.0;3]; }
        let mut s=[0.0f64;3]; for a in v { for i in 0..3 { s[i]+=a[i] as f64; } }
        [(s[0]/v.len() as f64) as f32,(s[1]/v.len() as f64) as f32,(s[2]/v.len() as f64) as f32]
    }
    fn q_conj(q:[f32;4])->[f32;4] { [q[0],-q[1],-q[2],-q[3]] }
    fn q_mul(a:[f32;4],b:[f32;4])->[f32;4] {
        [a[0]*b[0]-a[1]*b[1]-a[2]*b[2]-a[3]*b[3],
         a[0]*b[1]+a[1]*b[0]+a[2]*b[3]-a[3]*b[2],
         a[0]*b[2]-a[1]*b[3]+a[2]*b[0]+a[3]*b[1],
         a[0]*b[3]+a[1]*b[2]-a[2]*b[1]+a[3]*b[0]]
    }
    fn q_norm(mut q:[f32;4])->[f32;4] { let n=(q.iter().map(|x|x*x).sum::<f32>()).sqrt(); if n>1e-8 { for x in &mut q { *x/=n; } } q }
    fn q_rotate(q:[f32;4],v:[f32;3])->[f32;3] {
        let p=[0.0,v[0],v[1],v[2]]; let r=q_mul(q_mul(q,p),q_conj(q)); [r[1],r[2],r[3]]
    }
    fn euler(q:[f32;4])->[f32;3] {
        let [w,x,y,z]=q;
        let roll=(2.0*(w*x+y*z)).atan2(1.0-2.0*(x*x+y*y));
        let pitch=(2.0*(w*y-z*x)).clamp(-1.0,1.0).asin();
        let yaw=(2.0*(w*z+x*y)).atan2(1.0-2.0*(y*y+z*z));
        [roll.to_degrees(),pitch.to_degrees(),yaw.to_degrees()]
    }
    fn pixel(buf:&mut [u32],x:i32,y:i32,c:u32) { if x>=0 && y>=0 && (x as usize)<W && (y as usize)<H { buf[y as usize*W+x as usize]=c; } }
    fn line(buf:&mut [u32],mut x0:i32,mut y0:i32,x1:i32,y1:i32,c:u32) {
        let dx=(x1-x0).abs(); let sx=if x0<x1 {1}else{-1}; let dy=-(y1-y0).abs(); let sy=if y0<y1 {1}else{-1}; let mut err=dx+dy;
        loop { pixel(buf,x0,y0,c); if x0==x1 && y0==y1 {break;} let e2=2*err; if e2>=dy {err+=dy;x0+=sx;} if e2<=dx {err+=dx;y0+=sy;} }
    }
    fn text(buf:&mut [u32],x:i32,y:i32,s:&str,c:u32,scale:i32) {
        let mut cx=x;
        for ch in s.chars() { if let Some(g)=BASIC_FONTS.get(ch) { for (gy,row) in g.iter().enumerate() { for gx in 0..8 { if (*row>>gx)&1==1 { for sy in 0..scale { for sx in 0..scale { pixel(buf,cx+gx as i32*scale+sx,y+gy as i32*scale+sy,c); } } } } } } cx+=9*scale; }
    }
    fn project(v:[f32;3])->(i32,i32) {
        let camera=6.0f32; let denom=(camera-v[2]).max(0.5); let f=310.0/denom;
        ((W as f32*0.52+v[0]*f) as i32,(H as f32*0.53-v[1]*f) as i32)
    }
    fn draw3(buf:&mut [u32],a:[f32;3],b:[f32;3],q:[f32;4],c:u32) {
        let pa=project(q_rotate(q,a)); let pb=project(q_rotate(q,b)); line(buf,pa.0,pa.1,pb.0,pb.1,c);
    }
    fn draw_scene(buf:&mut [u32],q:[f32;4],angles:[f32;3],rate:f32,dt_ms:f32,calibrated:bool,bias:[f32;3],samples:u64) {
        buf.fill(0x101722);
        text(buf,28,22,"ROKID MAX 2  |  LIVE 3DOF ORIENTATION",0xE8F0FF,2);
        text(buf,30,62,if calibrated {"TRACKING  -  SIX AXIS FUSION"} else {"CALIBRATING GYRO - KEEP GLASSES STILL"},if calibrated {0x66E0A3}else{0xFFD166},1);
        // World axes (shown relative to the recenter reference).
        draw3(buf,[0.0,0.0,0.0],[1.8,0.0,0.0],q,0xFF6868);
        draw3(buf,[0.0,0.0,0.0],[0.0,1.8,0.0],q,0x72E09A);
        draw3(buf,[0.0,0.0,0.0],[0.0,0.0,1.8],q,0x70A7FF);
        // Stylized glasses frame: two rectangular lenses, bridge and temples.
        let v=[[-1.45,-0.52,0.0],[-0.12,-0.52,0.0],[-0.12,0.52,0.0],[-1.45,0.52,0.0],
               [0.12,-0.52,0.0],[1.45,-0.52,0.0],[1.45,0.52,0.0],[0.12,0.52,0.0],
               [-0.12,0.08,0.0],[0.12,0.08,0.0],[-1.45,0.15,-1.45],[1.45,0.15,-1.45],
               [-1.45,-0.15,-1.45],[1.45,-0.15,-1.45]];
        let edges=[(0,1),(1,2),(2,3),(3,0),(4,5),(5,6),(6,7),(7,4),(8,9),(3,10),(10,12),(6,11),(11,13)];
        for (a,b) in edges { draw3(buf,v[a],v[b],q,0xD6E6FF); }
        // Orientation panel.
        text(buf,690,130,"HEAD ROTATION",0xB9C9E2,1);
        text(buf,690,165,&format!("ROLL   {:+7.2} deg",angles[0]),0xFF8A8A,2);
        text(buf,690,210,&format!("PITCH  {:+7.2} deg",angles[1]),0x8DE4A9,2);
        text(buf,690,255,&format!("YAW    {:+7.2} deg",angles[2]),0x82B5FF,2);
        text(buf,690,330,&format!("RATE   {:6.1} Hz",rate),0xE8F0FF,1);
        text(buf,690,354,&format!("DT     {:6.3} ms",dt_ms),0xE8F0FF,1);
        text(buf,690,378,&format!("SAMPLES {samples}"),0xE8F0FF,1);
        text(buf,690,430,&format!("GYRO BIAS X {:+.5}",bias[0]),0xAAB8CC,1);
        text(buf,690,452,&format!("GYRO BIAS Y {:+.5}",bias[1]),0xAAB8CC,1);
        text(buf,690,474,&format!("GYRO BIAS Z {:+.5}",bias[2]),0xAAB8CC,1);
        text(buf,30,650,"R = RECENTER    ESC = QUIT    |    3DOF ONLY - NO POSITION TRACKING",0xAAB8CC,1);
        text(buf,30,674,"Relative orientation is visualized; yaw will drift without a validated heading reference.",0x8292AA,1);
    }

    println!("MaxSpatial shared-core visualizer v0.25.0");
    println!("Connect glasses, keep still for 3 seconds, then use R to recenter. ESC quits.");
    let device = RokidMax2Hid::open()?;
    let mut window=Window::new("MaxSpatial - Rokid Max 2 Live 3DoF Tracker",W,H,WindowOptions::default()).context("creating visualizer window")?;
    window.set_target_fps(60);
    let mut buffer=vec![0u32;W*H];
    let mut raw=BufWriter::new(File::create("rokid-v06-raw.csv")?);
    let mut out=BufWriter::new(File::create("rokid-v06-orientation.csv")?);
    writeln!(raw,"host_elapsed_us,report_id,report_len,report_hex")?;
    writeln!(out,"host_elapsed_us,device_timestamp_ns,dt_seconds,q_w,q_x,q_y,q_z,roll_deg,pitch_deg,yaw_deg,gyro_x,gyro_y,gyro_z,accel_x,accel_y,accel_z")?;

    let started=Instant::now();
    let mut bytes=[0u8;65];
    let mut calibration=Vec::<[f32;3]>::with_capacity(1500);
    let mut bias=[0.0f32;3]; let mut calibrated=false;
    let mut filter=MahonyImu::new(1.5,0.0);
    let mut reference=[1.0f32,0.0,0.0,0.0];
    let mut prev_ts:Option<u64>=None;
    let mut latest_sample:Option<ImuSample>=None;
    let mut latest_gyro=[0.0f32;3]; let mut latest_dt=0.0f32;
    let mut total=0u64; let mut window_count=0u64;
    let mut rate=0.0f32; let mut rate_clock=Instant::now();
    let mut last_flush=Instant::now();

    while window.is_open() && !window.is_key_down(Key::Escape) {
        // Drain queued HID samples without blocking the render loop.
        for _ in 0..100 {
            let n=match device.read_timeout(&mut bytes,0) { Ok(0)=>break,Ok(n)=>n,Err(_)=>break };
            total+=1; window_count+=1;
            let elapsed_us=started.elapsed().as_micros();
            let id=bytes[0];
            let hex=bytes[..n].iter().map(|b|format!("{b:02x}")).collect::<String>();
            writeln!(raw,"{elapsed_us},{id},{n},{hex}")?;
            if id==REPORT_ID_IMU {
                if let Some(s)=decode_imu_report(&bytes[..n]) {
                    if !calibrated {
                        if started.elapsed().as_secs_f32()<CALIBRATION_SECS { calibration.push(s.gyro); }
                        else {
                            bias=mean3(&calibration);
                            calibrated=filter.initialize_from_accel(s.accel);
                            reference=filter.orientation().q;
                            println!("Gyro calibration: {} samples; bias [{:.6}, {:.6}, {:.6}]",calibration.len(),bias[0],bias[1],bias[2]);
                        }
                    }
                    if calibrated {
                        let gyro=[s.gyro[0]-bias[0],s.gyro[1]-bias[1],s.gyro[2]-bias[2]];
                        let dt_ns=prev_ts.map(|p|s.device_timestamp_ticks.saturating_sub(p)).unwrap_or(0);
                        let dt=dt_ns as f32*1.0e-9;
                        let o=if dt>0.0001 && dt<0.05 { filter.update(gyro,s.accel,dt) } else { filter.orientation() };
                        let rel=q_norm(q_mul(q_conj(reference),o.q));
                        let a=euler(rel);
                        writeln!(out,"{elapsed_us},{},{dt:.9},{},{},{},{},{:.4},{:.4},{:.4},{},{},{},{},{},{}",
                            s.device_timestamp_ticks,o.q[0],o.q[1],o.q[2],o.q[3],a[0],a[1],a[2],gyro[0],gyro[1],gyro[2],s.accel[0],s.accel[1],s.accel[2])?;
                        latest_gyro=gyro; latest_dt=dt; latest_sample=Some(s);
                    }
                    prev_ts=Some(s.device_timestamp_ticks);
                }
            }
        }
        if window.is_key_pressed(Key::R,KeyRepeat::No) && calibrated {
            reference=filter.orientation().q;
            println!("Recentered orientation reference.");
        }
        if rate_clock.elapsed()>=Duration::from_secs(1) {
            rate=window_count as f32/rate_clock.elapsed().as_secs_f32();
            window_count=0; rate_clock=Instant::now();
        }
        let (q,angles)=if calibrated {
            let rel=q_norm(q_mul(q_conj(reference),filter.orientation().q));
            (rel,euler(rel))
        } else { ([1.0,0.0,0.0,0.0],[0.0;3]) };
        draw_scene(&mut buffer,q,angles,rate,latest_dt*1000.0,calibrated,bias,total);
        window.update_with_buffer(&buffer,W,H).context("updating visualizer window")?;
        if last_flush.elapsed()>=Duration::from_secs(1) { raw.flush()?;out.flush()?;last_flush=Instant::now(); }
    }
    raw.flush()?;out.flush()?;
    println!("Stopped. HID reports: {total}. Latest gyro: [{:.4},{:.4},{:.4}], accel norm: {:.3}",latest_gyro[0],latest_gyro[1],latest_gyro[2],latest_sample.map(|s|norm3(s.accel)).unwrap_or(0.0));
    println!("Saved rokid-v06-raw.csv and rokid-v06-orientation.csv");
    Ok(())
}
