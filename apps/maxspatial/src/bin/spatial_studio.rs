// Keep wgpu as a direct dependency to unify Metal (macOS) and Vulkan (Linux) backend features.
use wgpu as _;
mod native_renderer;
use anyhow::{Context, Result};
use eframe::egui;
use rokid_core::{
    ahrs::MahonyImu, camera_render_quaternion, decode_imu_report, euler, q_conj, q_mul,
    q_norm, q_rotate, q_slerp, q_from_euler_degrees, q_from_yaw_degrees, sensor_to_head_relative_quaternion,
    AnchorMode, SceneGraph, ScreenHit, MAX_SCREEN_ENTITIES, ImuSample, REPORT_ID_IMU,
};
use rokid_platform::{
    default_desktop_capture_backend, DesktopCaptureDisplay, DesktopFrame, RokidMax2Hid,
};
#[cfg(target_os = "macos")]
use rokid_core::SpatialInputEvent;
#[cfg(target_os = "macos")]
use rokid_platform::{spatial_input::MacOsSpatialInput, SpatialInputBackend};

use std::{
    fs::File,
    io::{BufWriter, Write},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread,
};

const W: usize = 1280;
const H: usize = 720;
const CALIBRATION_SECS: f32 = 3.0;
const MIN_CALIBRATION_SAMPLES: usize = 300;
const CALIBRATION_GYRO_LIMIT_RAD_S: f32 = 0.08;
const CALIBRATION_ACCEL_TOLERANCE: f32 = 0.9;
const STATIONARY_GYRO_LIMIT_RAD_S: f32 = 0.003;
const STATIONARY_ACCEL_TOLERANCE: f32 = 0.35;
const STATIONARY_BIAS_SETTLE_SECS: f32 = 3.0;
const STATIONARY_BIAS_TIME_CONSTANT_SECS: f32 = 120.0;
const RENDER_SMOOTHING_TIME_CONSTANT_SECS: f32 = 0.010;
const MAX_CAPTURE_SESSIONS: usize = 4;
#[cfg(target_os = "macos")]
const MAX_VIRTUAL_DISPLAYS: usize = 4;

fn vector_norm3(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn median(mut values: Vec<f32>) -> f32 {
    if values.is_empty() { return 0.0; }
    values.sort_by(|a, b| a.total_cmp(b));
    let middle = values.len() / 2;
    if values.len() % 2 == 0 {
        0.5 * (values[middle - 1] + values[middle])
    } else {
        values[middle]
    }
}

fn is_calibration_stationary(sample: &ImuSample) -> bool {
    vector_norm3(sample.gyro) < CALIBRATION_GYRO_LIMIT_RAD_S
        && (vector_norm3(sample.accel) - 9.80665).abs() < CALIBRATION_ACCEL_TOLERANCE
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewRenderer {
    NativeWgpu,
    EguiVector,
    SoftwareFallback,
}

fn pixel(buf: &mut [u32], x: i32, y: i32, c: u32) {
    if x >= 0 && y >= 0 && (x as usize) < W && (y as usize) < H {
        buf[y as usize * W + x as usize] = c;
    }
}

fn line(buf: &mut [u32], mut x0: i32, mut y0: i32, x1: i32, y1: i32, c: u32) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        pixel(buf, x0, y0, c);
        if x0 == x1 && y0 == y1 { break; }
        let e2 = 2 * err;
        if e2 >= dy { err += dy; x0 += sx; }
        if e2 <= dx { err += dx; y0 += sy; }
    }
}

fn project(v: [f32; 3]) -> Option<(i32, i32)> {
    let depth = v[2];
    if depth < 0.35 { return None; }
    let f = 700.0 / depth;
    Some(((W as f32 * 0.5 + v[0] * f) as i32, (H as f32 * 0.5 - v[1] * f) as i32))
}

fn world_line(buf: &mut [u32], q_view: [f32; 4], a: [f32; 3], b: [f32; 3], color: u32) {
    let va = q_rotate(q_view, a);
    let vb = q_rotate(q_view, b);
    if let (Some(pa), Some(pb)) = (project(va), project(vb)) {
        line(buf, pa.0, pa.1, pb.0, pb.1, color);
    }
}

fn render_scene(buf: &mut [u32], view_q: [f32; 4], calibrated: bool, distance: f32, scale: f32) {
    buf.fill(0x080D16);
    let z = distance;
    let hw = 2.10 * scale;
    let hh = 1.18 * scale;
    let corners = [[-hw, -hh, z], [hw, -hh, z], [hw, hh, z], [-hw, hh, z]];
    for i in 0..4 {
        world_line(buf, view_q, corners[i], corners[(i + 1) % 4], 0x75B8FF);
    }
    let inset = 0.10 * scale;
    let inner = [
        [-hw + inset, -hh + inset, z],
        [hw - inset, -hh + inset, z],
        [hw - inset, hh - inset, z],
        [-hw + inset, hh - inset, z],
    ];
    for i in 0..4 {
        world_line(buf, view_q, inner[i], inner[(i + 1) % 4], 0x29496D);
    }
    world_line(buf, view_q, [-0.22, 0.0, z], [0.22, 0.0, z], 0x4C789F);
    world_line(buf, view_q, [0.0, -0.22, z], [0.0, 0.22, z], 0x4C789F);
    for i in -4..=4 {
        let x = hw * i as f32 / 4.0;
        world_line(buf, view_q, [x, -hh, z], [x, hh, z], 0x172B40);
    }
    for i in -2..=2 {
        let y = hh * i as f32 / 2.0;
        world_line(buf, view_q, [-hw, y, z], [hw, y, z], 0x172B40);
    }
    world_line(buf, view_q, [-4.0, -1.7, z + 0.4], [4.0, -1.7, z + 0.4], 0x26374A);
    world_line(buf, view_q, [0.0, 0.0, z + 0.12], [0.65, 0.0, z + 0.12], 0xFF6B6B);
    world_line(buf, view_q, [0.0, 0.0, z + 0.12], [0.0, 0.65, z + 0.12], 0x70DDA8);
    world_line(buf, view_q, [0.0, 0.0, z + 0.12], [0.0, 0.0, z + 0.65], 0x75B8FF);

    // Small preview legend; app controls and numeric telemetry live in egui.
    let color = if calibrated { 0x70DDA8 } else { 0xFFD166 };
    for x in 24..280 {
        for y in 20..24 { pixel(buf, x, y, color); }
    }
}


/// Project a scene point into the preview rectangle. The 700/720 scale keeps
/// the same camera framing as the v0.10.x software renderer at 1280x720.
fn project_to_rect(v: [f32; 3], rect: egui::Rect) -> Option<egui::Pos2> {
    let depth = v[2];
    if depth < 0.35 { return None; }
    let f = (700.0 / depth) * (rect.height() / H as f32);
    Some(egui::pos2(
        rect.center().x + v[0] * f,
        rect.center().y - v[1] * f,
    ))
}

/// Draw scene-graph world-space lines through the same validated camera
/// quaternion and perspective projection used by the native wgpu path.
fn render_scene_graph_gpu(
    painter: &egui::Painter,
    rect: egui::Rect,
    view_q: [f32; 4],
    lines: &[rokid_core::SceneLine],
) {
    painter.rect_filled(rect, egui::CornerRadius::ZERO, egui::Color32::from_rgb(8, 13, 22));
    for item in lines {
        let a = q_rotate(view_q, item.start);
        let b = q_rotate(view_q, item.end);
        if let (Some(pa), Some(pb)) = (project_to_rect(a, rect), project_to_rect(b, rect)) {
            let c = egui::Color32::from_rgb(item.color[0], item.color[1], item.color[2]);
            painter.line_segment([pa, pb], egui::Stroke::new(1.35, c));
        }
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragKind {
    Move,
    Resize,
    Rotate,
}

#[derive(Clone, Copy)]
struct ScreenDrag {
    screen_id: u64,
    kind: DragKind,
    start_pointer: egui::Pos2,
    start_transform: rokid_core::Transform,
    start_width: f32,
    start_height: f32,
    view_q: [f32; 4],
    preview_rect: egui::Rect,
}

fn project_world_point(
    point: [f32; 3],
    view_q: [f32; 4],
    rect: egui::Rect,
) -> Option<egui::Pos2> {
    let view = q_rotate(view_q, point);
    if view[2] <= 0.35 { return None; }
    let factor = (700.0 / view[2]) * (rect.height() / H as f32);
    Some(egui::pos2(
        rect.center().x + view[0] * factor,
        rect.center().y - view[1] * factor,
    ))
}


fn spatial_pointer_ray(pointer: egui::Pos2, rect: egui::Rect, view_q: [f32; 4]) -> [f32; 3] {
    // Match project_world_point / WGSL projection: focal length 700 at a
    // 720-point reference height. Transform the camera ray back to world space.
    let scale = 720.0 / (700.0 * rect.height().max(1.0));
    let view_direction = [
        (pointer.x - rect.center().x) * scale,
        (rect.center().y - pointer.y) * scale,
        1.0,
    ];
    q_rotate(q_conj(q_norm(view_q)), view_direction)
}

fn point_in_quad(point: egui::Pos2, quad: [egui::Pos2; 4]) -> bool {
    // Ray-casting polygon test. Screen quads may be rotated in the preview.
    let mut inside = false;
    let mut j = 3;
    for i in 0..4 {
        let yi = quad[i].y;
        let yj = quad[j].y;
        let xi = quad[i].x;
        let xj = quad[j].x;
        let crosses = (yi > point.y) != (yj > point.y)
            && point.x < (xj - xi) * (point.y - yi) / ((yj - yi).abs().max(1.0e-6) * (if yj >= yi { 1.0 } else { -1.0 })) + xi;
        if crosses { inside = !inside; }
        j = i;
    }
    inside
}

fn projected_quad(
    scene: &SceneGraph,
    screen_id: u64,
    view_q: [f32; 4],
    rect: egui::Rect,
) -> Option<[egui::Pos2; 4]> {
    let corners = scene.screen_quad(screen_id, view_q)?;
    Some([
        project_world_point(corners[0], view_q, rect)?,
        project_world_point(corners[1], view_q, rect)?,
        project_world_point(corners[2], view_q, rect)?,
        project_world_point(corners[3], view_q, rect)?,
    ])
}

fn screen_hit_test(
    scene: &SceneGraph,
    pointer: egui::Pos2,
    view_q: [f32; 4],
    rect: egui::Rect,
) -> Option<u64> {
    for screen in scene.screens().iter().rev().filter(|screen| screen.visible) {
        if let Some(quad) = projected_quad(scene, screen.id, view_q, rect) {
            if point_in_quad(pointer, quad) { return Some(screen.id); }
        }
    }
    None
}

fn selected_handles(
    scene: &SceneGraph,
    screen_id: u64,
    view_q: [f32; 4],
    rect: egui::Rect,
) -> Option<(egui::Pos2, egui::Pos2, [egui::Pos2; 4])> {
    let quad = projected_quad(scene, screen_id, view_q, rect)?;
    let top_mid = egui::pos2(
        (quad[2].x + quad[3].x) * 0.5,
        (quad[2].y + quad[3].y) * 0.5,
    );
    let rotate = top_mid + egui::vec2(0.0, -30.0);
    Some((quad[1], rotate, quad))
}

fn draw_selection_overlay(
    painter: &egui::Painter,
    scene: &SceneGraph,
    screen_id: u64,
    view_q: [f32; 4],
    rect: egui::Rect,
) {
    let Some((resize, rotate, quad)) = selected_handles(scene, screen_id, view_q, rect) else { return; };
    let stroke = egui::Stroke::new(1.6, egui::Color32::from_rgb(255, 205, 90));
    painter.add(egui::Shape::closed_line(quad.to_vec(), stroke));
    let top_mid = egui::pos2((quad[2].x + quad[3].x) * 0.5, (quad[2].y + quad[3].y) * 0.5);
    painter.line_segment([top_mid, rotate], stroke);
    painter.circle_filled(resize, 6.0, egui::Color32::from_rgb(255, 205, 90));
    painter.circle_filled(rotate, 6.0, egui::Color32::from_rgb(112, 221, 168));
    painter.circle_stroke(resize, 8.5, egui::Stroke::new(1.0, egui::Color32::WHITE));
    painter.circle_stroke(rotate, 8.5, egui::Stroke::new(1.0, egui::Color32::WHITE));
}

struct CaptureSession {
    screen_id: u64,
    display_id: u32,
    display_name: String,
    frame_rx: Receiver<DesktopFrame>,
    status_rx: Receiver<String>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    frame: Option<Arc<DesktopFrame>>,
    frame_count: u64,
    fps_clock: Instant,
    frames_in_window: u64,
    fps: f32,
    status: String,
    fit: native_renderer::TextureFitMode,
}

struct SpatialStudio {
    connected: bool,
    sample_rx: Receiver<ImuSample>,
    status_rx: Receiver<String>,
    device_error: Option<String>,
    filter: MahonyImu,
    reference: [f32; 4],
    calibration: Vec<[f32; 3]>,
    bias: [f32; 3],
    calibrated: bool,
    stationary_duration_s: f32,
    render_q: [f32; 4],
    render_pose_clock: Instant,
    started: Instant,
    prev_ts: Option<u64>,
    distance: f32,
    scale: f32,
    pointer_sensitivity: f32,
    scroll_sensitivity: f32,
    scene: SceneGraph,
    selected_screen_id: u64,
    screen_drag: Option<ScreenDrag>,
    auto_aspect: bool,
    texture_fit: native_renderer::TextureFitMode,
    rate: f32,
    rate_clock: Instant,
    samples_in_window: u64,
    total_samples: u64,
    angles: [f32; 3],
    gyro: [f32; 3],
    accel: [f32; 3],
    dt_ms: f32,
    max_angles: [f32; 3],
    buffer: Vec<u32>,
    texture: egui::TextureHandle,
    renderer_mode: PreviewRenderer,
    native_renderer_ready: bool,
    spatial_mode: bool,
    #[cfg(target_os = "macos")]
    spatial_input: Option<Box<dyn SpatialInputBackend>>,
    #[cfg(target_os = "macos")]
    spatial_pointer: Option<egui::Pos2>,
    #[cfg(target_os = "macos")]
    spatial_pointer_hit: Option<ScreenHit>,
    #[cfg(target_os = "macos")]
    spatial_pressed_target: Option<(u32, f32, f32, u8)>,
    #[cfg(target_os = "macos")]
    spatial_last_posted: Option<(u64, u32, f32, f32)>,
    log: Option<BufWriter<File>>,
    log_path: Option<String>,
    log_rows_since_flush: u32,
    status: String,
    capture_displays: Vec<DesktopCaptureDisplay>,
    selected_capture_display: Option<u32>,
    display_list_rx: Receiver<std::result::Result<Vec<DesktopCaptureDisplay>, String>>,
    capture_sessions: Vec<CaptureSession>,
    capture_status: String,
    #[cfg(target_os = "macos")]
    virtual_displays: Vec<rokid_platform::virtual_display::MacOsVirtualDisplay>,
    #[cfg(target_os = "macos")]
    virtual_display_status: String,
}

impl SpatialStudio {
    fn set_spatial_mode(&mut self, ctx: &egui::Context, enabled: bool) {
        if enabled && !self.native_renderer_ready {
            self.capture_status =
                "Spatial Desktop requires the Native wgpu renderer, which is unavailable on this system.".into();
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if enabled && self.spatial_input.is_none() {
                match MacOsSpatialInput::start() {
                    Ok(input) => {
                        self.spatial_input = Some(Box::new(input));
                        self.capture_status = "Spatial input ready. Click a desktop to focus it; press Escape to exit.".into();
                    }
                    Err(error) => {
                        self.capture_status = format!("Spatial input unavailable: {error:#}");
                    }
                }
            }
            if let Some(input) = &self.spatial_input {
                input.set_enabled(enabled);
                if !enabled {
                    input.set_focused(false);
                }
            }
            if enabled {
                self.spatial_pointer = None;
                self.spatial_pointer_hit = None;
                self.spatial_pressed_target = None;
                self.spatial_last_posted = None;
            }
        }
        self.spatial_mode = enabled;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(enabled));
        #[cfg(target_os = "macos")]
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(!enabled || self.spatial_input.is_none()));
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let texture = cc.egui_ctx.load_texture(
            "spatial-preview",
            egui::ColorImage::filled([1, 1], egui::Color32::BLACK),
            egui::TextureOptions::NEAREST,
        );
        let mut app = Self {
            connected: false,
            sample_rx: mpsc::sync_channel(1).1,
            status_rx: mpsc::channel().1,
            device_error: None,
            filter: MahonyImu::new(1.5, 0.0),
            reference: [1.0, 0.0, 0.0, 0.0],
            calibration: Vec::with_capacity(1500),
            bias: [0.0; 3],
            calibrated: false,
            stationary_duration_s: 0.0,
            render_q: [1.0, 0.0, 0.0, 0.0],
            render_pose_clock: Instant::now(),
            started: Instant::now(),
            prev_ts: None,
            distance: 3.5,
            scale: 1.0,
            pointer_sensitivity: 1.0,
            scroll_sensitivity: 1.0,
            scene: SceneGraph::default(),
            selected_screen_id: 1,
            screen_drag: None,
            auto_aspect: true,
            texture_fit: native_renderer::TextureFitMode::Fit,
            rate: 0.0,
            rate_clock: Instant::now(),
            samples_in_window: 0,
            total_samples: 0,
            angles: [0.0; 3],
            gyro: [0.0; 3],
            accel: [0.0; 3],
            dt_ms: 0.0,
            max_angles: [0.0; 3],
            buffer: vec![0; W * H],
            texture,
            renderer_mode: PreviewRenderer::NativeWgpu,
            native_renderer_ready: native_renderer::initialize(cc),
            spatial_mode: false,
            #[cfg(target_os = "macos")]
            spatial_input: None,
            #[cfg(target_os = "macos")]
            spatial_pointer: None,
            #[cfg(target_os = "macos")]
            spatial_pointer_hit: None,
            #[cfg(target_os = "macos")]
            spatial_pressed_target: None,
            #[cfg(target_os = "macos")]
            spatial_last_posted: None,
            log: None,
            log_path: None,
            log_rows_since_flush: 0,
            status: "Connecting to Rokid Max 2…".to_owned(),
            capture_displays: Vec::new(),
            selected_capture_display: None,
            display_list_rx: mpsc::channel().1,
            capture_sessions: Vec::new(),
            capture_status: "Not capturing".into(),
            #[cfg(target_os = "macos")]
            virtual_displays: Vec::new(),
            #[cfg(target_os = "macos")]
            virtual_display_status: "No virtual displays created".into(),
        };
        app.connect_device();
        app
    }

    fn connect_device(&mut self) {
        let (sample_tx, sample_rx) = mpsc::sync_channel::<ImuSample>(2048);
        let (status_tx, status_rx) = mpsc::channel::<String>();
        self.sample_rx = sample_rx;
        self.status_rx = status_rx;
        self.connected = false;
        self.device_error = None;
        self.status = "Connecting to Rokid Max 2 in background…".into();
        thread::Builder::new().name("rokid-hid-reader".into()).spawn(move || {
            let device = match RokidMax2Hid::open() {
                Ok(device) => {
                    let _ = status_tx.send("connected".into());
                    device
                }
                Err(error) => {
                    let _ = status_tx.send(format!("error:{error:#}"));
                    return;
                }
            };
            let mut bytes = [0u8; 65];
            loop {
                match device.read_timeout(&mut bytes, 100) {
                    Ok(0) => continue,
                    Ok(n) if n == 64 && bytes[0] == REPORT_ID_IMU => {
                        if let Some(sample) = decode_imu_report(&bytes[..n]) {
                            if sample_tx.send(sample).is_err() { break; }
                        }
                    }
                    Ok(_) => continue,
                    Err(error) => {
                        let _ = status_tx.send(format!("error:HID read error: {error:#}"));
                        break;
                    }
                }
            }
        }).expect("failed to start HID reader thread");
    }

    fn create_log(&mut self) -> Result<()> {
        let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let path = format!("rokid-tracking-v0.20.1-{epoch}.csv");
        let file = File::create(&path).context("creating tracking CSV")?;
        let mut log = BufWriter::new(file);
        writeln!(log, "elapsed_s,event,device_timestamp_ticks,flags,dt_s,sensor_gyro_x,sensor_gyro_y,sensor_gyro_z,sensor_accel_x,sensor_accel_y,sensor_accel_z,accel_norm,mag_sensor_x,mag_sensor_y,mag_sensor_z,mag_norm,q_sensor_w,q_sensor_x,q_sensor_y,q_sensor_z,q_head_rel_w,q_head_rel_x,q_head_rel_y,q_head_rel_z,head_roll_deg,head_pitch_deg,head_yaw_deg")?;
        log.flush()?;
        self.log = Some(log);
        self.log_path = Some(path);
        Ok(())
    }

    fn recenter(&mut self) {
        if !self.calibrated { return; }
        self.reference = self.filter.orientation().q;
        self.render_q = [1.0, 0.0, 0.0, 0.0];
        self.render_pose_clock = Instant::now();
        self.max_angles = [0.0; 3];
        if let (Some(log), Some(ts)) = (self.log.as_mut(), self.prev_ts) {
            let q = self.filter.orientation().q;
            let _ = writeln!(log, "{:.6},RECENTER,{ts},0,0,0,0,0,0,0,0,0,0,0,0,0,{:.8},{:.8},{:.8},{:.8},1,0,0,0,0,0,0",
                self.started.elapsed().as_secs_f64(), q[0], q[1], q[2], q[3]);
            let _ = log.flush();
        }
        self.status = "Spatial anchor recentered".into();
    }

    fn process_imu(&mut self) {
        while let Ok(message) = self.status_rx.try_recv() {
            if message == "connected" {
                self.connected = true;
                self.device_error = None;
                self.started = Instant::now();
                self.calibration.clear();
                self.bias = [0.0; 3];
                self.calibrated = false;
                self.stationary_duration_s = 0.0;
                self.render_q = [1.0, 0.0, 0.0, 0.0];
                self.render_pose_clock = Instant::now();
                self.prev_ts = None;
                self.filter = MahonyImu::new(1.5, 0.0);
                self.reference = [1.0, 0.0, 0.0, 0.0];
                match self.create_log() {
                    Ok(()) => self.status = "Device connected — keep glasses still for calibration.".into(),
                    Err(e) => self.status = format!("Connected, but could not create CSV log: {e:#}"),
                }
            } else if let Some(error) = message.strip_prefix("error:") {
                self.connected = false;
                self.device_error = Some(error.to_owned());
                self.status = "Rokid Max 2 not connected".into();
            }
        }
        for _ in 0..120 {
            let s = match self.sample_rx.try_recv() {
                Ok(sample) => sample,
                Err(_) => break,
            };
            self.total_samples += 1;
            self.samples_in_window += 1;
            if !self.calibrated {
                if self.started.elapsed().as_secs_f32() < CALIBRATION_SECS {
                    if is_calibration_stationary(&s) {
                        self.calibration.push(s.gyro);
                    }
                } else if self.calibration.len() >= MIN_CALIBRATION_SAMPLES {
                    // Median is robust against occasional sensor spikes during the
                    // stationary calibration window.
                    for i in 0..3 {
                        self.bias[i] = median(self.calibration.iter().map(|g| g[i]).collect());
                    }
                    self.calibrated = self.filter.initialize_from_accel(s.accel);
                    if self.calibrated {
                        self.reference = self.filter.orientation().q;
                        self.status = format!(
                            "Calibrated from {} stationary samples",
                            self.calibration.len()
                        );
                    }
                } else {
                    self.status = format!(
                        "Keep glasses still — collecting stationary samples ({}/{})",
                        self.calibration.len(),
                        MIN_CALIBRATION_SAMPLES
                    );
                    // Keep collecting beyond the initial window until enough
                    // stationary samples are available.
                    if is_calibration_stationary(&s) {
                        self.calibration.push(s.gyro);
                    }
                }
            }

            let mut sample_dt = 0.0f32;
            let sensor_accel = s.accel;
            let mut corrected_gyro = s.gyro;
            if self.calibrated {
                corrected_gyro = [
                    s.gyro[0] - self.bias[0],
                    s.gyro[1] - self.bias[1],
                    s.gyro[2] - self.bias[2],
                ];
                if let Some(prev) = self.prev_ts {
                    let dt = s.device_timestamp_ticks.saturating_sub(prev) as f32 * 1.0e-9;
                    if (0.0001..0.05).contains(&dt) {
                        sample_dt = dt;

                        // Only trim residual gyro bias after a sustained, very
                        // strict stationary test. This is deliberately slow and
                        // never changes the AHRS gains or coordinate transforms.
                        let accel_norm = vector_norm3(sensor_accel);
                        if vector_norm3(corrected_gyro) < STATIONARY_GYRO_LIMIT_RAD_S
                            && (accel_norm - 9.80665).abs() < STATIONARY_ACCEL_TOLERANCE
                        {
                            self.stationary_duration_s += dt;
                            if self.stationary_duration_s >= STATIONARY_BIAS_SETTLE_SECS {
                                let alpha = (dt / STATIONARY_BIAS_TIME_CONSTANT_SECS).clamp(0.0, 0.001);
                                for i in 0..3 {
                                    self.bias[i] += corrected_gyro[i] * alpha;
                                }
                                corrected_gyro = [
                                    s.gyro[0] - self.bias[0],
                                    s.gyro[1] - self.bias[1],
                                    s.gyro[2] - self.bias[2],
                                ];
                            }
                        } else {
                            self.stationary_duration_s = 0.0;
                        }

                        self.filter.update(corrected_gyro, sensor_accel, dt);
                    }
                }
            }
            self.prev_ts = Some(s.device_timestamp_ticks);
            self.gyro = corrected_gyro;
            self.accel = sensor_accel;
            self.dt_ms = sample_dt * 1000.0;

            if self.calibrated {
                let current = self.filter.orientation();
                let rel_sensor = q_norm(q_mul(q_conj(self.reference), current.q));
                let rel_head = sensor_to_head_relative_quaternion(rel_sensor);
                self.angles = euler(rel_head);
                for i in 0..3 {
                    self.max_angles[i] = self.max_angles[i].max(self.angles[i].abs());
                }
                let accel_norm = (s.accel[0]*s.accel[0] + s.accel[1]*s.accel[1] + s.accel[2]*s.accel[2]).sqrt();
                let mag_norm = (s.mag[0]*s.mag[0] + s.mag[1]*s.mag[1] + s.mag[2]*s.mag[2]).sqrt();
                if let Some(log) = self.log.as_mut() {
                    let _ = writeln!(log,
                        "{:.6},SAMPLE,{},{},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.8},{:.8},{:.8},{:.8},{:.8},{:.8},{:.8},{:.8},{:.4},{:.4},{:.4}",
                        self.started.elapsed().as_secs_f64(), s.device_timestamp_ticks, s.flags,
                        sample_dt, corrected_gyro[0], corrected_gyro[1], corrected_gyro[2],
                        sensor_accel[0], sensor_accel[1], sensor_accel[2], accel_norm,
                        s.mag[0], s.mag[1], s.mag[2], mag_norm,
                        current.q[0], current.q[1], current.q[2], current.q[3],
                        rel_head[0], rel_head[1], rel_head[2], rel_head[3],
                        self.angles[0], self.angles[1], self.angles[2]);
                    self.log_rows_since_flush += 1;
                    if self.log_rows_since_flush >= 100 {
                        let _ = log.flush();
                        self.log_rows_since_flush = 0;
                    }
                }
            }
        }
        if self.rate_clock.elapsed() >= Duration::from_secs(1) {
            self.rate = self.samples_in_window as f32 / self.rate_clock.elapsed().as_secs_f32();
            self.samples_in_window = 0;
            self.rate_clock = Instant::now();
        }
    }


    fn begin_screen_drag(
        &mut self,
        pointer: egui::Pos2,
        rect: egui::Rect,
        view_q: [f32; 4],
    ) {
        let selected = self.selected_screen_id;
        let mut target = None;
        let mut kind = DragKind::Move;

        if let Some((resize, rotate, _)) = selected_handles(&self.scene, selected, view_q, rect) {
            if pointer.distance(resize) <= 14.0 {
                target = Some(selected);
                kind = DragKind::Resize;
            } else if pointer.distance(rotate) <= 14.0 {
                target = Some(selected);
                kind = DragKind::Rotate;
            }
        }

        if target.is_none() {
            if let Some(hit) = screen_hit_test(&self.scene, pointer, view_q, rect) {
                self.selected_screen_id = hit;
                target = Some(hit);
                kind = DragKind::Move;
            }
        }

        let Some(screen_id) = target else { return; };
        let Some(screen) = self.scene.screen(screen_id) else { return; };
        if screen.interaction_locked { return; }
        self.screen_drag = Some(ScreenDrag {
            screen_id,
            kind,
            start_pointer: pointer,
            start_transform: screen.transform,
            start_width: screen.width,
            start_height: screen.height,
            view_q,
            preview_rect: rect,
        });
    }

    fn update_screen_drag(&mut self, pointer: egui::Pos2) {
        let Some(drag) = self.screen_drag else { return; };
        let delta_px = pointer - drag.start_pointer;
        let Some(screen) = self.scene.screen_mut(drag.screen_id) else { return; };

        match drag.kind {
            DragKind::Move => {
                let depth = q_rotate(drag.view_q, drag.start_transform.position)[2].max(0.5);
                let units_per_pixel = depth * 720.0
                    / (700.0 * drag.preview_rect.height().max(1.0));
                let camera_delta = [
                    delta_px.x * units_per_pixel,
                    -delta_px.y * units_per_pixel,
                    0.0,
                ];
                let position_delta = match screen.anchor {
                    AnchorMode::WorldLocked => q_rotate(q_conj(drag.view_q), camera_delta),
                    AnchorMode::HeadLocked => camera_delta,
                };
                screen.transform = drag.start_transform;
                for i in 0..3 {
                    screen.transform.position[i] += position_delta[i];
                }
            }
            DragKind::Resize => {
                let depth = q_rotate(drag.view_q, drag.start_transform.position)[2].max(0.5);
                let units_per_pixel = depth * 720.0
                    / (700.0 * drag.preview_rect.height().max(1.0));
                let camera_delta = [
                    delta_px.x * units_per_pixel,
                    -delta_px.y * units_per_pixel,
                    0.0,
                ];
                let world_delta = match screen.anchor {
                    AnchorMode::WorldLocked => q_rotate(q_conj(drag.view_q), camera_delta),
                    AnchorMode::HeadLocked => camera_delta,
                };
                let local_delta = q_rotate(q_conj(drag.start_transform.rotation), world_delta);
                let aspect = (drag.start_width / drag.start_height.max(0.1)).max(0.1);
                let width_from_x = drag.start_width + 2.0 * local_delta[0];
                // The resize handle is bottom-right: moving it down increases height.
                let height_from_y = drag.start_height - 2.0 * local_delta[1];
                let width_from_y = height_from_y * aspect;
                let width = if (width_from_x - drag.start_width).abs()
                    > (width_from_y - drag.start_width).abs()
                {
                    width_from_x
                } else {
                    width_from_y
                }.clamp(0.5, 12.0);
                screen.transform = drag.start_transform;
                screen.width = width;
                screen.height = (width / aspect).clamp(0.3, 8.0);
            }
            DragKind::Rotate => {
                let yaw_delta = delta_px.x * 0.25;
                screen.transform = drag.start_transform;
                let local_yaw = q_from_yaw_degrees(yaw_delta);
                screen.transform.rotation = q_norm(q_mul(drag.start_transform.rotation, local_yaw));
            }
        }
    }

    fn refresh_capture_displays(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.display_list_rx = rx;
        self.capture_status = "Looking for available desktop displays…".into();
        thread::Builder::new().name("desktop-display-enumeration".into()).spawn(move || {
            let backend = default_desktop_capture_backend();
            let result = backend.enumerate_displays().map_err(|error| format!("{error:#}"));
            let _ = tx.send(result);
        }).ok();
    }

    fn start_capture(&mut self) {
        let Some(display_id) = self.selected_capture_display else {
            self.capture_status = "Select a source display first".into();
            return;
        };
        let screen_id = self.selected_screen_id;
        if self.capture_sessions.len() >= MAX_CAPTURE_SESSIONS {
            self.capture_status = format!("Capture limit reached ({MAX_CAPTURE_SESSIONS} simultaneous displays)");
            return;
        }
        if self.capture_sessions.iter().any(|session| session.screen_id == screen_id) {
            self.capture_status = "The selected spatial screen already has a capture session".into();
            return;
        }
        if self.capture_sessions.iter().any(|session| session.display_id == display_id) {
            self.capture_status = "That source display is already assigned to another spatial screen".into();
            return;
        }
        let display_name = self.capture_displays.iter()
            .find(|display| display.id == display_id)
            .map(|display| display.name.clone())
            .unwrap_or_else(|| format!("Display {display_id}"));

        let backend = default_desktop_capture_backend();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let (frame_tx, frame_rx) = mpsc::sync_channel(1);
        let (status_tx, status_rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name(format!("desktop-capture-{display_id}"))
            .spawn(move || {
                let result = backend.capture_display(display_id, &worker_stop, frame_tx);
                let message = match result {
                    Ok(()) => "Capture stopped".to_owned(),
                    Err(error) => format!("Capture error: {error:#}"),
                };
                let _ = status_tx.send(message);
            });

        match worker {
            Ok(handle) => {
                self.capture_sessions.push(CaptureSession {
                    screen_id,
                    display_id,
                    display_name: display_name.clone(),
                    frame_rx,
                    status_rx,
                    stop,
                    thread: Some(handle),
                    frame: None,
                    frame_count: 0,
                    fps_clock: Instant::now(),
                    frames_in_window: 0,
                    fps: 0.0,
                    status: "Starting…".into(),
                    fit: self.texture_fit,
                });
                self.capture_status = format!("{display_name} assigned to spatial screen {screen_id}");
            }
            Err(error) => {
                self.capture_status = format!("Could not start capture worker thread: {error}");
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn update_spatial_pointer(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        let mut button_events = Vec::new();
        let mut scroll_events = Vec::new();
        let mut should_exit = false;
        if let Some(input) = &self.spatial_input {
            while let Ok(event) = input.try_recv() {
                match event {
                    SpatialInputEvent::MouseDelta { dx, dy } => {
                        let current = self.spatial_pointer.unwrap_or_else(|| rect.center());
                        let scale = self.pointer_sensitivity;
                        self.spatial_pointer = Some(egui::pos2(
                            (current.x + dx as f32 * scale).clamp(rect.left(), rect.right()),
                            (current.y + dy as f32 * scale).clamp(rect.top(), rect.bottom()),
                        ));
                    }
                    SpatialInputEvent::MouseButton { button, down } => {
                        button_events.push((button, down));
                    }
                    SpatialInputEvent::Scroll { delta_x, delta_y, continuous } => {
                        scroll_events.push((delta_x, delta_y, continuous));
                    }
                    SpatialInputEvent::ExitSpatialMode => should_exit = true,
                }
            }
        }
        if should_exit {
            self.set_spatial_mode(ctx, false);
            return;
        }

        let pointer = *self.spatial_pointer.get_or_insert_with(|| rect.center());
        let ray = spatial_pointer_ray(pointer, rect, self.render_q);
        let hit = self.scene.hit_test_ray([0.0, 0.0, 0.0], ray, self.render_q);
        self.spatial_pointer_hit = hit;

        let target = hit.and_then(|hit| {
            self.capture_sessions.iter()
                .find(|session| session.screen_id == hit.screen_id)
                .map(|session| (hit.screen_id, session.display_id, hit.uv))
        });

        // During a drag, follow the current spatial hit across virtual displays.
        // Keep the last valid target only while the pointer is between screens;
        // this lets a native drag continue without prematurely releasing it.
        let routed_target = if let Some((_, _, _, button)) = self.spatial_pressed_target {
            if let Some(current_target) = target {
                self.spatial_pressed_target = Some((current_target.1, current_target.2[0], current_target.2[1], button));
                Some(current_target)
            } else {
                self.spatial_pressed_target.and_then(|(display, u, v, _)| {
                    self.capture_sessions.iter()
                        .find(|session| session.display_id == display)
                        .map(|session| (session.screen_id, display, [u, v]))
                })
            }
        } else { target };

        if let (Some(input), Some((screen_id, display_id, uv))) = (&self.spatial_input, routed_target) {
            let should_move = self.spatial_last_posted.is_none_or(|(last_screen, last_display, u, v)| {
                last_screen != screen_id || last_display != display_id
                    || (u - uv[0]).abs() > 0.001 || (v - uv[1]).abs() > 0.001
            });
            if should_move {
                let result = if let Some((_, _, _, button)) = self.spatial_pressed_target {
                    input.post_mouse_drag(display_id, uv[0], uv[1], button)
                } else {
                    input.post_mouse_move(display_id, uv[0], uv[1])
                };
                if let Err(error) = result {
                    self.capture_status = format!("Mouse movement forwarding failed: {error:#}");
                } else {
                    self.spatial_last_posted = Some((screen_id, display_id, uv[0], uv[1]));
                }
            }
        } else {
            self.spatial_last_posted = None;
        }

        if let (Some(input), Some((_, display_id, uv))) = (&self.spatial_input, routed_target) {
            for (delta_x, delta_y, continuous) in scroll_events {
                if let Err(error) = input.post_scroll(
                    display_id, uv[0], uv[1],
                    delta_x * self.scroll_sensitivity as f64,
                    delta_y * self.scroll_sensitivity as f64,
                    continuous,
                ) {
                    self.capture_status = format!("Scroll forwarding failed: {error:#}");
                }
            }
        }

        for (button, down) in button_events {
            if down {
                if let (Some(input), Some((_, display_id, uv))) = (&self.spatial_input, routed_target) {
                    if let Err(error) = input.post_mouse_button(display_id, uv[0], uv[1], button, true) {
                        self.capture_status = format!("Mouse click forwarding failed: {error:#}");
                    } else {
                        input.set_focused(true);
                        self.spatial_pressed_target = Some((display_id, uv[0], uv[1], button));
                    }
                }
            } else if let (Some(input), Some((display_id, u, v, pressed_button))) =
                (&self.spatial_input, self.spatial_pressed_target.take())
            {
                if let Err(error) = input.post_mouse_button(display_id, u, v, pressed_button, false) {
                    self.capture_status = format!("Mouse release forwarding failed: {error:#}");
                }
            }
        }
    }

    fn stop_capture(&mut self, screen_id: u64) {
        if let Some(session) = self.capture_sessions.iter_mut().find(|session| session.screen_id == screen_id) {
            session.stop.store(true, Ordering::Relaxed);
            session.status = "Stopping…".into();
        }
    }

    fn process_desktop_capture(&mut self) {
        if let Ok(result) = self.display_list_rx.try_recv() {
            match result {
                Ok(displays) => {
                    self.selected_capture_display = displays.first().map(|display| display.id);
                    self.capture_status = format!("Found {} display(s)", displays.len());
                    self.capture_displays = displays;
                }
                Err(error) => self.capture_status = error,
            }
        }

        let mut finished = Vec::new();
        for session in &mut self.capture_sessions {
            while let Ok(frame) = session.frame_rx.try_recv() {
                if self.auto_aspect && frame.width > 0 && frame.height > 0 {
                    if let Some(screen) = self.scene.screen_mut(session.screen_id) {
                        screen.height = screen.width * frame.height as f32 / frame.width as f32;
                    }
                }
                session.frame = Some(Arc::new(frame));
                session.frame_count += 1;
                session.frames_in_window += 1;
                session.status = "Capturing".into();
            }
            if let Ok(message) = session.status_rx.try_recv() {
                session.status = message;
            }
            if session.fps_clock.elapsed() >= Duration::from_secs(1) {
                session.fps = session.frames_in_window as f32
                    / session.fps_clock.elapsed().as_secs_f32();
                session.frames_in_window = 0;
                session.fps_clock = Instant::now();
            }
            if session.thread.as_ref().is_some_and(|handle| handle.is_finished()) {
                finished.push(session.screen_id);
            }
        }

        // Remove sessions only after their worker has exited; join before dropping.
        self.capture_sessions.retain_mut(|session| {
            if finished.contains(&session.screen_id) {
                if let Some(handle) = session.thread.take() {
                    let _ = handle.join();
                }
                false
            } else {
                true
            }
        });

        // A removed spatial screen must not leave a capture worker running.
        let valid_screen_ids: std::collections::HashSet<u64> =
            self.scene.screens().iter().map(|screen| screen.id).collect();
        for session in &mut self.capture_sessions {
            if !valid_screen_ids.contains(&session.screen_id) {
                session.stop.store(true, Ordering::Relaxed);
            }
        }
    }

    fn update_render_pose(&mut self) {
        let target = if self.calibrated {
            let current_q = self.filter.orientation().q;
            let rel_sensor = q_norm(q_mul(q_conj(self.reference), current_q));
            camera_render_quaternion(rel_sensor)
        } else {
            [1.0, 0.0, 0.0, 0.0]
        };
        let now = Instant::now();
        let dt = now.duration_since(self.render_pose_clock).as_secs_f32().clamp(0.0, 0.1);
        self.render_pose_clock = now;
        let alpha = if dt <= 0.0 {
            0.0
        } else {
            1.0 - (-dt / RENDER_SMOOTHING_TIME_CONSTANT_SECS).exp()
        };
        self.render_q = q_slerp(self.render_q, target, alpha);
    }

    fn render_preview(&mut self) {
        render_scene(&mut self.buffer, self.render_q, self.calibrated, self.distance, self.scale);

        // Convert the stable software preview into RGBA for egui's GPU texture.
        let mut rgba = Vec::with_capacity(W * H * 4);
        for &c in &self.buffer {
            rgba.push(((c >> 16) & 0xff) as u8);
            rgba.push(((c >> 8) & 0xff) as u8);
            rgba.push((c & 0xff) as u8);
            rgba.push(255);
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([W, H], &rgba);
        self.texture.set(image, egui::TextureOptions::NEAREST);
    }
}

impl eframe::App for SpatialStudio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.process_imu();
        self.process_desktop_capture();
        self.update_render_pose();
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::R)) { self.recenter(); }
        if ctx.input(|i| i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)) {
            if let Some(screen) = self.scene.screen_mut(self.selected_screen_id) {
                screen.transform.position[2] = (screen.transform.position[2] - 0.25).clamp(0.5, 12.0);
                self.distance = screen.transform.position[2];
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Minus)) {
            if let Some(screen) = self.scene.screen_mut(self.selected_screen_id) {
                screen.transform.position[2] = (screen.transform.position[2] + 0.25).clamp(0.5, 12.0);
                self.distance = screen.transform.position[2];
            }
        }
        if self.renderer_mode == PreviewRenderer::SoftwareFallback { self.render_preview(); }
        ctx.request_repaint_after(Duration::from_millis(16));

        // F11 toggles the immersive output. Escape always returns to configuration.
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.set_spatial_mode(&ctx, !self.spatial_mode);
        } else if self.spatial_mode && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.set_spatial_mode(&ctx, false);
        }

        if self.spatial_mode {
            let rect = ui.max_rect();
            #[cfg(target_os = "macos")]
            self.update_spatial_pointer(&ctx, rect);
            let painter = ui.painter_at(rect);
            painter.rect_filled(
                rect,
                egui::CornerRadius::ZERO,
                egui::Color32::from_rgb(4, 6, 10),
            );

            let render_q = self.render_q;
            let scene_lines = self.scene.render_lines(render_q);
            let captures: Vec<native_renderer::ScreenCaptureRender> = self.capture_sessions
                .iter()
                .filter_map(|session| {
                    let frame = session.frame.clone()?;
                    let quad = self.scene.screen_quad(session.screen_id, render_q)?;
                    Some(native_renderer::ScreenCaptureRender {
                        screen_id: session.screen_id,
                        quad,
                        frame,
                        fit: session.fit,
                    })
                })
                .collect();

            native_renderer::add_to_painter(
                &painter,
                rect,
                render_q,
                &scene_lines,
                captures,
            );
            #[cfg(target_os = "macos")]
            if let Some(hit) = self.spatial_pointer_hit {
                if let Some(quad) = projected_quad(&self.scene, hit.screen_id, render_q, rect) {
                    let highlight = egui::Color32::from_rgb(90, 220, 190);
                    painter.add(egui::Shape::closed_line(
                        quad.to_vec(),
                        egui::Stroke::new(2.6, highlight),
                    ));
                }
            }
            #[cfg(target_os = "macos")]
            if let Some(pointer) = self.spatial_pointer {
                painter.circle_filled(pointer, 4.5, egui::Color32::from_rgb(255, 235, 150));
                painter.circle_stroke(pointer, 8.0, egui::Stroke::new(1.4, egui::Color32::WHITE));
            }
            #[cfg(target_os = "macos")]
            if self.spatial_input.is_none() {
                painter.text(
                    egui::pos2(rect.center().x, rect.bottom() - 28.0),
                    egui::Align2::CENTER_CENTER,
                    "Input unavailable — grant Accessibility + Input Monitoring permissions, then restart",
                    egui::FontId::proportional(14.0),
                    egui::Color32::from_rgb(255, 190, 105),
                );
            }
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }

        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("MaxSpatial");
                ui.separator();
                ui.label(egui::RichText::new("v0.25.0").weak());
                ui.separator();
                let (label, color) = if self.calibrated {
                    ("TRACKING", egui::Color32::from_rgb(90, 210, 145))
                } else if self.connected {
                    ("CALIBRATING", egui::Color32::from_rgb(240, 190, 85))
                } else {
                    ("DISCONNECTED", egui::Color32::from_rgb(230, 105, 105))
                };
                ui.colored_label(color, label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Enter Spatial Desktop  [F11]")
                        .on_hover_text("First move this window onto the Rokid Max 2 display. Press Escape to return.")
                        .clicked()
                    {
                        self.set_spatial_mode(&ctx, true);
                    }
                    if ui.button("Recenter  [R]").clicked() { self.recenter(); }
                    if !self.connected && ui.button("Reconnect").clicked() { self.connect_device(); }
                });
            });
        });

        egui::Panel::left("controls")
            .resizable(true)
            .default_size(260.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                ui.heading("Spatial input");
                ui.add(egui::Slider::new(&mut self.pointer_sensitivity, 0.25..=3.0)
                    .logarithmic(false).text("Pointer sensitivity"));
                ui.add(egui::Slider::new(&mut self.scroll_sensitivity, 0.25..=3.0)
                    .logarithmic(false).text("Scroll speed"));
                #[cfg(target_os = "macos")]
                if let Some(hit) = self.spatial_pointer_hit {
                    let screen_name = self.scene.screen(hit.screen_id)
                        .map(|screen| screen.name.as_str()).unwrap_or("Unknown screen");
                    ui.label(format!("Pointer target: {screen_name}"));
                } else {
                    ui.label("Pointer target: no screen");
                }
                ui.separator();
                ui.heading("Tracking");
                ui.label(&self.status);
                if let Some(error) = &self.device_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                ui.separator();
                ui.label("Head orientation");
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(255, 130, 130), "ROLL");
                        ui.heading(format!("{:+.2}°", self.angles[0]));
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(130, 225, 165), "PITCH");
                        ui.heading(format!("{:+.2}°", self.angles[1]));
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(130, 175, 255), "YAW");
                        ui.heading(format!("{:+.2}°", self.angles[2]));
                    });
                });
                ui.separator();
                ui.label(format!("Sample rate: {:.1} Hz", self.rate));
                ui.label(format!("Last sample dt: {:.3} ms", self.dt_ms));
                ui.label(format!("Samples: {}", self.total_samples));
                ui.label(format!(
                    "Stationary bias trim: {}",
                    if self.stationary_duration_s >= STATIONARY_BIAS_SETTLE_SECS { "active" } else { "waiting" }
                ));
                ui.label(format!("Gyro bias: [{:.5}, {:.5}, {:.5}] rad/s", self.bias[0], self.bias[1], self.bias[2]));
                ui.separator();
                ui.heading("Scene graph");
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.scene.screens().len() < MAX_SCREEN_ENTITIES, egui::Button::new("+ Add screen")).clicked() {
                        self.selected_screen_id = self.scene.add_screen();
                    }
                    if ui.button("Remove selected").clicked() {
                        if self.scene.remove_screen(self.selected_screen_id) {
                            self.selected_screen_id = self.scene.screens()[0].id;
                        }
                    }
                });
                let screen_entries: Vec<(u64, String)> = self.scene.screens().iter()
                    .map(|screen| (screen.id, screen.name.clone())).collect();
                for (id, name) in screen_entries {
                    if ui.selectable_label(self.selected_screen_id == id, name).clicked() {
                        self.selected_screen_id = id;
                    }
                }
                if let Some(screen) = self.scene.screen_mut(self.selected_screen_id) {
                    ui.separator();
                    ui.checkbox(&mut screen.visible, "Visible");
                    ui.checkbox(&mut screen.interaction_locked, "Lock pointer manipulation");
                    let anchor_label = match screen.anchor {
                        AnchorMode::WorldLocked => "World locked",
                        AnchorMode::HeadLocked => "Head locked",
                    };
                    egui::ComboBox::from_label("Anchor mode")
                        .selected_text(anchor_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut screen.anchor, AnchorMode::WorldLocked, "World locked");
                            ui.selectable_value(&mut screen.anchor, AnchorMode::HeadLocked, "Head locked");
                        });
                    ui.label("Position (world / head-relative metres)");
                    ui.add(egui::Slider::new(&mut screen.transform.position[0], -10.0..=10.0).text("X"));
                    ui.add(egui::Slider::new(&mut screen.transform.position[1], -6.0..=6.0).text("Y"));
                    ui.add(egui::Slider::new(&mut screen.transform.position[2], 0.5..=12.0).text("Z"));
                    ui.label("Screen dimensions (metres)");
                    ui.checkbox(&mut self.auto_aspect, "Automatic source aspect ratio");
                    if self.auto_aspect {
                        if let Some(frame) = self.capture_sessions.iter()
                            .find(|session| session.screen_id == self.selected_screen_id)
                            .and_then(|session| session.frame.as_ref())
                        {
                            if frame.width > 0 && frame.height > 0 {
                                screen.height = screen.width * frame.height as f32 / frame.width as f32;
                                ui.small(format!("Source: {}×{} ({:.3}:1)", frame.width, frame.height,
                                    frame.width as f32 / frame.height as f32));
                            }
                        } else {
                            ui.small("Auto aspect applies when this screen's capture starts.");
                        }
                    } else {
                        ui.add(egui::Slider::new(&mut screen.height, 0.3..=8.0).text("Height"));
                    }
                    ui.add(egui::Slider::new(&mut screen.width, 1.0..=12.0).text("Width"));
                    ui.label("Default texture mapping for new capture sessions");
                    egui::ComboBox::from_id_salt("texture_fit_mode")
                        .selected_text(match self.texture_fit {
                            native_renderer::TextureFitMode::Fit => "Fit (no crop)",
                            native_renderer::TextureFitMode::Fill => "Fill (crop edges)",
                            native_renderer::TextureFitMode::Stretch => "Stretch",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.texture_fit, native_renderer::TextureFitMode::Fit, "Fit (no crop)");
                            ui.selectable_value(&mut self.texture_fit, native_renderer::TextureFitMode::Fill, "Fill (crop edges)");
                            ui.selectable_value(&mut self.texture_fit, native_renderer::TextureFitMode::Stretch, "Stretch");
                        });
                    ui.label("Screen presets");
                    egui::ComboBox::from_id_salt("screen_aspect_preset")
                        .selected_text("Choose format…")
                        .show_ui(ui, |ui| {
                            for (label, aspect) in [
                                ("16:9 · Standard", 16.0 / 9.0),
                                ("16:10 · Productivity", 16.0 / 10.0),
                                ("4:3 · Classic", 4.0 / 3.0),
                                ("21:9 · Ultrawide", 21.0 / 9.0),
                                ("32:9 · Super ultrawide", 32.0 / 9.0),
                            ] {
                                if ui.selectable_label(false, label).clicked() {
                                    self.auto_aspect = false;
                                    screen.height = screen.width / aspect;
                                }
                            }
                        });
                    ui.label("Local rotation (degrees)");
                    let mut rotation = euler(screen.transform.rotation);
                    let mut rotation_changed = false;
                    rotation_changed |= ui.add(egui::Slider::new(&mut rotation[0], -180.0..=180.0).text("Roll")).changed();
                    rotation_changed |= ui.add(egui::Slider::new(&mut rotation[1], -180.0..=180.0).text("Pitch")).changed();
                    rotation_changed |= ui.add(egui::Slider::new(&mut rotation[2], -180.0..=180.0).text("Yaw")).changed();
                    if rotation_changed {
                        screen.transform.rotation = q_from_euler_degrees(rotation[0], rotation[1], rotation[2]);
                    }
                    if ui.button("Face initial viewer").clicked() {
                        let yaw = screen.transform.position[0]
                            .atan2(screen.transform.position[2])
                            .to_degrees();
                        screen.transform.rotation = q_from_yaw_degrees(yaw);
                    }
                    ui.small("Sets a fixed world-space angle toward the original viewer position.");
                }
                if let Some(screen) = self.scene.screen(self.selected_screen_id) {
                    self.distance = screen.transform.position[2];
                    self.scale = screen.width / 4.2;
                }
                ui.separator();
                #[cfg(target_os = "macos")]
                {
                    ui.heading("Virtual displays");
                    ui.small(format!(
                        "Experimental macOS private API · fixed 1920×1080 @ 60 Hz · {}/{} created",
                        self.virtual_displays.len(), MAX_VIRTUAL_DISPLAYS
                    ));

                    let can_create = self.virtual_displays.len() < MAX_VIRTUAL_DISPLAYS;
                    if ui.add_enabled(
                        can_create,
                        egui::Button::new("＋ Create virtual display")
                    ).clicked() {
                        let next_number = (1..=MAX_VIRTUAL_DISPLAYS as u32)
                            .find(|n| !self.virtual_displays.iter().any(|d|
                                d.name() == format!("MaxSpatial Virtual {n}")
                            ))
                            .unwrap_or(self.virtual_displays.len() as u32 + 1);
                        let name = format!("MaxSpatial Virtual {next_number}");
                        match rokid_platform::virtual_display::MacOsVirtualDisplay::create(
                            &name, 1920, 1080, 60.0
                        ) {
                            Ok(display) => {
                                self.virtual_display_status = format!(
                                    "Created {} (ID {}). Refresh the source list to capture it.",
                                    display.name(), display.display_id()
                                );
                                self.virtual_displays.push(display);
                                self.refresh_capture_displays();
                            }
                            Err(error) => {
                                self.virtual_display_status = format!("Creation failed: {error:#}");
                            }
                        }
                    }

                    if self.virtual_displays.is_empty() {
                        ui.small("No virtual displays created yet.");
                    } else {
                        let virtual_rows: Vec<(u32, String, bool)> = self.virtual_displays.iter()
                            .map(|display| (
                                display.display_id(),
                                display.name().to_owned(),
                                self.capture_sessions.iter().any(|session|
                                    session.display_id == display.display_id()
                                )
                            ))
                            .collect();
                        for (display_id, display_name, is_capturing) in virtual_rows {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(&display_name);
                                    ui.small(format!("Display ID {display_id} · 1920×1080 @ 60 Hz"));
                                    if is_capturing {
                                        ui.small("In use by a capture session");
                                    }
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let remove = ui.add_enabled(
                                            !is_capturing,
                                            egui::Button::new("Remove")
                                        );
                                        if remove.clicked() {
                                            if let Some(index) = self.virtual_displays.iter()
                                                .position(|d| d.display_id() == display_id)
                                            {
                                                let display = self.virtual_displays.remove(index);
                                                display.close();
                                                self.virtual_display_status = format!(
                                                    "Released {display_name}. macOS removal is asynchronous; refresh the source list shortly."
                                                );
                                            }
                                        }
                                    }
                                );
                            });
                            ui.separator();
                        }
                    }
                    ui.small(&self.virtual_display_status);
                    if !can_create {
                        ui.small("Virtual display limit reached. Remove one before creating another.");
                    }
                    ui.separator();
                }
                ui.heading("Desktop capture");
                ui.label("macOS ScreenCaptureKit · up to 4 independent sessions · 1920×1080 max per source");
                ui.horizontal(|ui| {
                    if ui.button("Refresh displays").clicked() {
                        self.refresh_capture_displays();
                    }
                });
                if self.capture_displays.is_empty() {
                    ui.small("Refresh to enumerate displays. Screen Recording permission is required on macOS.");
                } else {
                    let selected_name = self.capture_displays.iter()
                        .find(|display| Some(display.id) == self.selected_capture_display)
                        .map(|display| display.name.clone())
                        .unwrap_or_else(|| "Select display".into());
                    egui::ComboBox::from_label("Source display")
                        .selected_text(selected_name)
                        .show_ui(ui, |ui| {
                            for display in &self.capture_displays {
                                let assigned = self.capture_sessions.iter()
                                    .any(|session| session.display_id == display.id);
                                let label = if assigned {
                                    format!("{} · assigned", display.name)
                                } else {
                                    display.name.clone()
                                };
                                ui.add_enabled_ui(!assigned, |ui| {
                                    ui.selectable_value(
                                        &mut self.selected_capture_display,
                                        Some(display.id),
                                        label,
                                    );
                                });
                            }
                        });
                }
                let selected_screen_capturing = self.capture_sessions.iter()
                    .any(|session| session.screen_id == self.selected_screen_id);
                ui.horizontal(|ui| {
                    if selected_screen_capturing {
                        if ui.button("Stop capture for selected screen").clicked() {
                            self.stop_capture(self.selected_screen_id);
                        }
                    } else {
                        let source_available = self.selected_capture_display.is_some_and(|display_id|
                            !self.capture_sessions.iter().any(|session| session.display_id == display_id));
                        if ui.add_enabled(source_available, egui::Button::new("Assign source → selected screen")).clicked() {
                            self.start_capture();
                        }
                    }
                });
                ui.label(&self.capture_status);
                if self.capture_sessions.is_empty() {
                    ui.small("No active capture sessions. Assign a different source display to each spatial screen.");
                } else {
                    ui.label(format!("Active capture sessions: {}", self.capture_sessions.len()));
                    let session_rows: Vec<(u64, String, String)> = self.capture_sessions.iter()
                        .map(|session| {
                            let frame_info = session.frame.as_ref().map(|frame|
                                format!("{}×{} · {:.1} FPS", frame.width, frame.height, session.fps)
                            ).unwrap_or_else(|| session.status.clone());
                            (session.screen_id, session.display_name.clone(), frame_info)
                        })
                        .collect();
                    for (screen_id, display_name, info) in session_rows {
                        ui.horizontal(|ui| {
                            ui.label(format!("Screen {screen_id}: {display_name}"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Stop").clicked() {
                                    self.stop_capture(screen_id);
                                }
                            });
                        });
                        ui.small(info);
                        if let Some(session) = self.capture_sessions.iter_mut()
                            .find(|session| session.screen_id == screen_id)
                        {
                            egui::ComboBox::from_id_salt(("screen_texture_fit", screen_id))
                                .selected_text(match session.fit {
                                    native_renderer::TextureFitMode::Fit => "Fit",
                                    native_renderer::TextureFitMode::Fill => "Fill",
                                    native_renderer::TextureFitMode::Stretch => "Stretch",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut session.fit, native_renderer::TextureFitMode::Fit, "Fit (no crop)");
                                    ui.selectable_value(&mut session.fit, native_renderer::TextureFitMode::Fill, "Fill (crop edges)");
                                    ui.selectable_value(&mut session.fit, native_renderer::TextureFitMode::Stretch, "Stretch");
                                });
                        }
                    }
                }
                ui.small("Each spatial screen owns an independent capture worker and GPU texture. Use Native wgpu 3D.");
                ui.separator();
                ui.label("Renderer");
                if !self.native_renderer_ready {
                    ui.colored_label(egui::Color32::LIGHT_RED, "Native wgpu renderer unavailable; using fallback.");
                    self.renderer_mode = PreviewRenderer::EguiVector;
                }
                ui.radio_value(&mut self.renderer_mode, PreviewRenderer::NativeWgpu, "Native wgpu 3D");
                ui.radio_value(&mut self.renderer_mode, PreviewRenderer::EguiVector, "GPU vector fallback");
                ui.radio_value(&mut self.renderer_mode, PreviewRenderer::SoftwareFallback, "Software fallback (single screen)");
                ui.label("Preview: click to select, drag to move, yellow handle to resize, green handle to rotate. Lock prevents manipulation.");
                ui.label("World-locked screens stay fixed in the scene. Head-locked screens follow your head.");
                ui.separator();
                ui.heading("Session");
                ui.label(format!("Max roll: {:.1}°", self.max_angles[0]));
                ui.label(format!("Max pitch: {:.1}°", self.max_angles[1]));
                ui.label(format!("Max yaw: {:.1}°", self.max_angles[2]));
                if let Some(path) = &self.log_path {
                    ui.add(egui::Label::new(egui::RichText::new(path).small().weak()).wrap());
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(egui::RichText::new("3DoF orientation · no positional tracking").weak().small());
                });
                    });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Spatial preview");
            ui.label("Spatial preview · move this window to Rokid, press F11. Mouse/keyboard routing is experimental; Escape exits.");
            let available = ui.available_size();
            let aspect = W as f32 / H as f32;
            let mut size = available;
            if size.x / size.y > aspect {
                size.x = size.y * aspect;
            } else {
                size.y = size.x / aspect;
            }
            size.x = size.x.max(100.0);
            size.y = size.y.max(56.0);
            ui.centered_and_justified(|ui| {
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                let interaction_view_q = self.render_q;

                if response.drag_started() {
                    if let Some(pointer) = response.interact_pointer_pos() {
                        self.begin_screen_drag(pointer, rect, interaction_view_q);
                    }
                }
                if response.dragged() {
                    if let Some(pointer) = response.interact_pointer_pos() {
                        self.update_screen_drag(pointer);
                    }
                }
                if response.drag_stopped() {
                    self.screen_drag = None;
                }
                if response.clicked() {
                    if let Some(pointer) = response.interact_pointer_pos() {
                        if let Some(hit) = screen_hit_test(&self.scene, pointer, interaction_view_q, rect) {
                            self.selected_screen_id = hit;
                        }
                    }
                }
                if self.renderer_mode == PreviewRenderer::NativeWgpu && self.native_renderer_ready {
                    let render_q = self.render_q;
                    let scene_lines = self.scene.render_lines(render_q);
                    let captures: Vec<native_renderer::ScreenCaptureRender> = self.capture_sessions
                        .iter()
                        .filter_map(|session| {
                            let frame = session.frame.clone()?;
                            let quad = self.scene.screen_quad(session.screen_id, render_q)?;
                            Some(native_renderer::ScreenCaptureRender {
                                screen_id: session.screen_id,
                                quad,
                                frame,
                                fit: session.fit,
                            })
                        })
                        .collect();
                    painter.rect_filled(rect, egui::CornerRadius::ZERO, egui::Color32::from_rgb(8, 13, 22));
                    native_renderer::add_to_painter(
                        &painter,
                        rect,
                        render_q,
                        &scene_lines,
                        captures,
                    );
                } else if self.renderer_mode == PreviewRenderer::EguiVector {
                    let render_q = self.render_q;
                    let scene_lines = self.scene.render_lines(render_q);
                    render_scene_graph_gpu(&painter, rect, render_q, &scene_lines);
                    if !self.capture_sessions.is_empty() {
                        ui.label("Desktop texture mapping requires Native wgpu 3D.");
                    }
                } else {
                    painter.image(
                        self.texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                draw_selection_overlay(
                    &painter,
                    &self.scene,
                    self.selected_screen_id,
                    self.render_q,
                    rect,
                );
            });
        });
    }

}

impl Drop for SpatialStudio {
    fn drop(&mut self) {
        for session in &self.capture_sessions {
            session.stop.store(true, Ordering::Relaxed);
        }
        for session in &mut self.capture_sessions {
            if let Some(handle) = session.thread.take() {
                let _ = handle.join();
            }
        }
        if let Some(log) = self.log.as_mut() {
            let _ = log.flush();
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1000.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MaxSpatial",
        options,
        Box::new(|cc| Ok(Box::new(SpatialStudio::new(cc)))),
    )
}
