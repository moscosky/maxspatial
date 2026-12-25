//! macOS spatial pointer input capture and Quartz event forwarding.
//!
//! An active session event tap captures physical mouse deltas and buttons while
//! Spatial Desktop is fullscreen. Synthetic Quartz events are tagged so the
//! tap does not capture its own output. Keyboard events are forwarded to the
//! last clicked virtual display's foreground application.

use anyhow::{anyhow, bail, Result};
use crate::input::SpatialInputBackend;
use rokid_core::SpatialInputEvent;
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

const EVENT_TAP_SESSION: u32 = 1;
const EVENT_TAP_HEAD_INSERT: u32 = 0;
const EVENT_TAP_DEFAULT: u32 = 0;
const EVENT_MOUSE_DOWN: u32 = 1;
const EVENT_MOUSE_UP: u32 = 2;
const EVENT_RIGHT_DOWN: u32 = 3;
const EVENT_RIGHT_UP: u32 = 4;
const EVENT_MOUSE_MOVED: u32 = 5;
const EVENT_LEFT_DRAGGED: u32 = 6;
const EVENT_RIGHT_DRAGGED: u32 = 7;
const EVENT_KEY_DOWN: u32 = 10;
const EVENT_KEY_UP: u32 = 11;
const EVENT_FLAGS_CHANGED: u32 = 12;
const EVENT_OTHER_DOWN: u32 = 25;
const EVENT_OTHER_UP: u32 = 26;
const EVENT_OTHER_DRAGGED: u32 = 27;
const EVENT_SCROLL_WHEEL: u32 = 22;
const EVENT_TAP_DISABLED_TIMEOUT: u32 = 0xFFFF_FFFE;
const EVENT_TAP_DISABLED_USER_INPUT: u32 = 0xFFFF_FFFF;
const FIELD_KEYBOARD_KEYCODE: u32 = 9;
const FIELD_SOURCE_USER_DATA: u32 = 42;
const FIELD_SCROLL_DELTA_AXIS1: u32 = 11;
const FIELD_SCROLL_DELTA_AXIS2: u32 = 12;
const FIELD_SCROLL_CONTINUOUS: u32 = 88;
const FIELD_SCROLL_POINT_DELTA_AXIS1: u32 = 96;
const FIELD_SCROLL_POINT_DELTA_AXIS2: u32 = 97;
const SYNTHETIC_TAG: i64 = 0x524B_4453;
const ESCAPE_KEYCODE: i64 = 53;
const MOUSE_BUTTON_LEFT: u32 = 0;
const MOUSE_BUTTON_RIGHT: u32 = 1;
const MOUSE_BUTTON_OTHER: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type EventTapCallback = unsafe extern "C" fn(
    proxy: *mut c_void,
    event_type: u32,
    event: *mut c_void,
    user_info: *mut c_void,
) -> *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: EventTapCallback,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventGetType(event: *mut c_void) -> u32;
    fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
    fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    fn CGEventGetDoubleValueField(event: *mut c_void, field: u32) -> f64;
    fn CGEventCreateCopy(event: *mut c_void) -> *mut c_void;
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventSetDoubleValueField(event: *mut c_void, field: u32, value: f64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGEventCreateMouseEvent(
        source: *mut c_void,
        mouse_type: u32,
        point: CGPoint,
        button: u32,
    ) -> *mut c_void;
    fn CGEventCreateScrollWheelEvent(
        source: *mut c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
        wheel3: i32,
    ) -> *mut c_void;
    fn CGEventSetLocation(event: *mut c_void, location: CGPoint);
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(
        allocator: *const c_void,
        port: *mut c_void,
        order: isize,
    ) -> *mut c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    fn CFRelease(object: *mut c_void);
    static kCFRunLoopDefaultMode: *const c_void;
}

struct TapState {
    enabled: Arc<AtomicBool>,
    focused: Arc<AtomicBool>,
    tx: SyncSender<SpatialInputEvent>,
    last_mouse: Mutex<Option<CGPoint>>,
    tap: AtomicUsize,
}

unsafe extern "C" fn event_tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: *mut c_void,
    user_info: *mut c_void,
) -> *mut c_void {
    if event.is_null() || user_info.is_null() {
        return event;
    }
    let state = &*(user_info as *const TapState);

    if event_type == EVENT_TAP_DISABLED_TIMEOUT || event_type == EVENT_TAP_DISABLED_USER_INPUT {
        let tap = state.tap.load(Ordering::Relaxed) as *mut c_void;
        if !tap.is_null() {
            CGEventTapEnable(tap, true);
        }
        return event;
    }

    if !state.enabled.load(Ordering::Relaxed) {
        if event_type == EVENT_MOUSE_MOVED
            || event_type == EVENT_LEFT_DRAGGED
            || event_type == EVENT_RIGHT_DRAGGED
            || event_type == EVENT_OTHER_DRAGGED
        {
            if let Ok(mut previous) = state.last_mouse.lock() {
                *previous = Some(CGEventGetLocation(event));
            }
        }
        return event;
    }

    // Events posted by this backend are passed through untouched, but also
    // refresh the mouse baseline so the next physical delta excludes the
    // synthetic cursor relocation between virtual displays.
    if CGEventGetIntegerValueField(event, FIELD_SOURCE_USER_DATA) == SYNTHETIC_TAG {
        if event_type == EVENT_MOUSE_MOVED
            || event_type == EVENT_LEFT_DRAGGED
            || event_type == EVENT_RIGHT_DRAGGED
            || event_type == EVENT_OTHER_DRAGGED
        {
            if let Ok(mut previous) = state.last_mouse.lock() {
                *previous = Some(CGEventGetLocation(event));
            }
        }
        return event;
    }

    match event_type {
        EVENT_MOUSE_MOVED | EVENT_LEFT_DRAGGED | EVENT_RIGHT_DRAGGED | EVENT_OTHER_DRAGGED => {
            let current = CGEventGetLocation(event);
            if let Ok(mut previous) = state.last_mouse.lock() {
                if let Some(previous) = *previous {
                    let dx = current.x - previous.x;
                    let dy = current.y - previous.y;
                    if dx.abs() + dy.abs() > 0.0 {
                        let _ = state.tx.try_send(SpatialInputEvent::MouseDelta { dx, dy });
                    }
                }
                *previous = Some(current);
            }
            ptr::null_mut()
        }
        EVENT_MOUSE_DOWN | EVENT_MOUSE_UP
        | EVENT_RIGHT_DOWN | EVENT_RIGHT_UP
        | EVENT_OTHER_DOWN | EVENT_OTHER_UP => {
            let (button, down) = match event_type {
                EVENT_MOUSE_DOWN => (0, true),
                EVENT_MOUSE_UP => (0, false),
                EVENT_RIGHT_DOWN => (1, true),
                EVENT_RIGHT_UP => (1, false),
                EVENT_OTHER_DOWN => (2, true),
                _ => (2, false),
            };
            let _ = state.tx.try_send(SpatialInputEvent::MouseButton { button, down });
            ptr::null_mut()
        }
        EVENT_SCROLL_WHEEL => {
            let continuous = CGEventGetIntegerValueField(event, FIELD_SCROLL_CONTINUOUS) != 0;
            let (delta_x, delta_y) = if continuous {
                (
                    CGEventGetDoubleValueField(event, FIELD_SCROLL_POINT_DELTA_AXIS2),
                    CGEventGetDoubleValueField(event, FIELD_SCROLL_POINT_DELTA_AXIS1),
                )
            } else {
                (
                    CGEventGetIntegerValueField(event, FIELD_SCROLL_DELTA_AXIS2) as f64,
                    CGEventGetIntegerValueField(event, FIELD_SCROLL_DELTA_AXIS1) as f64,
                )
            };
            if delta_x != 0.0 || delta_y != 0.0 {
                let _ = state.tx.try_send(SpatialInputEvent::Scroll { delta_x, delta_y, continuous });
            }
            ptr::null_mut()
        }
        EVENT_KEY_DOWN | EVENT_KEY_UP | EVENT_FLAGS_CHANGED => {
            let keycode = CGEventGetIntegerValueField(event, FIELD_KEYBOARD_KEYCODE);
            if event_type == EVENT_KEY_DOWN && keycode == ESCAPE_KEYCODE {
                let _ = state.tx.try_send(SpatialInputEvent::ExitSpatialMode);
                ptr::null_mut()
            } else if state.focused.load(Ordering::Relaxed) {
                let copy = CGEventCreateCopy(event);
                if !copy.is_null() {
                    CGEventSetIntegerValueField(copy, FIELD_SOURCE_USER_DATA, SYNTHETIC_TAG);
                    CGEventPost(0, copy);
                    CFRelease(copy);
                }
                ptr::null_mut()
            } else {
                event
            }
        }
        _ => event,
    }
}

pub struct MacOsSpatialInput {
    enabled: Arc<AtomicBool>,
    focused: Arc<AtomicBool>,
    rx: Receiver<SpatialInputEvent>,
}

impl MacOsSpatialInput {
    /// Start a persistent event tap. Call only in response to an explicit
    /// user action; macOS may display privacy permission prompts.
    pub fn start() -> Result<Self> {
        unsafe {
            if !CGPreflightListenEventAccess() {
                let _ = CGRequestListenEventAccess();
            }
            if !CGPreflightPostEventAccess() {
                let _ = CGRequestPostEventAccess();
            }
        }

        let enabled = Arc::new(AtomicBool::new(false));
        let focused = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(256);
        let thread_enabled = enabled.clone();
        let thread_focused = focused.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);

        thread::Builder::new()
            .name("maxspatial-input-tap".into())
            .spawn(move || {
                let mut state = Box::new(TapState {
                    enabled: thread_enabled,
                    focused: thread_focused,
                    tx,
                    last_mouse: Mutex::new(None),
                    tap: AtomicUsize::new(0),
                });
                let user_info = (&mut *state as *mut TapState).cast::<c_void>();
                let event_mask = [
                    EVENT_MOUSE_DOWN, EVENT_MOUSE_UP, EVENT_RIGHT_DOWN, EVENT_RIGHT_UP,
                    EVENT_MOUSE_MOVED, EVENT_LEFT_DRAGGED, EVENT_RIGHT_DRAGGED,
                    EVENT_KEY_DOWN, EVENT_KEY_UP, EVENT_FLAGS_CHANGED,
                    EVENT_OTHER_DOWN, EVENT_OTHER_UP, EVENT_OTHER_DRAGGED,
                    EVENT_SCROLL_WHEEL,
                ]
                .into_iter()
                .fold(0_u64, |mask, kind| mask | (1_u64 << kind));

                let tap = unsafe {
                    CGEventTapCreate(
                        EVENT_TAP_SESSION,
                        EVENT_TAP_HEAD_INSERT,
                        EVENT_TAP_DEFAULT,
                        event_mask,
                        event_tap_callback,
                        user_info,
                    )
                };
                if tap.is_null() {
                    let _ = ready_tx.send(Err(
                        "macOS denied the input event tap. Grant MaxSpatial (or Terminal, if launched with Cargo) Accessibility and Input Monitoring permissions in System Settings → Privacy & Security, then restart the app.".to_owned()
                    ));
                    return;
                }
                state.tap.store(tap as usize, Ordering::Relaxed);

                let source = unsafe { CFMachPortCreateRunLoopSource(ptr::null(), tap, 0) };
                if source.is_null() {
                    unsafe { CFRelease(tap); }
                    let _ = ready_tx.send(Err("Could not create the macOS input event run-loop source".into()));
                    return;
                }
                let run_loop = unsafe { CFRunLoopGetCurrent() };
                unsafe {
                    CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode);
                    CGEventTapEnable(tap, true);
                }
                let _ = ready_tx.send(Ok(()));
                unsafe { CFRunLoopRun(); }
                unsafe {
                    CFRelease(source);
                    CFRelease(tap);
                }
            })
            .map_err(|error| anyhow!("starting macOS input event thread: {error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self { enabled, focused, rx }),
            Ok(Err(message)) => bail!(message),
            Err(error) => Err(anyhow!("timed out starting macOS input event tap: {error}")),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let was_enabled = self.enabled.swap(enabled, Ordering::Relaxed);
        if enabled && !was_enabled {
            while self.rx.try_recv().is_ok() {}
        }
        if !enabled {
            self.focused.store(false, Ordering::Relaxed);
        }
    }

    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Relaxed);
    }

    pub fn try_recv(&self) -> std::result::Result<SpatialInputEvent, TryRecvError> {
        self.rx.try_recv()
    }

    pub fn post_mouse_move(&self, display_id: u32, u: f32, v: f32) -> Result<()> {
        self.post_mouse_event(display_id, u, v, EVENT_MOUSE_MOVED, MOUSE_BUTTON_LEFT)
    }

    /// Forward pointer motion while a button is held. Quartz requires the
    /// matching dragged event type for native window movement and selection.
    pub fn post_mouse_drag(&self, display_id: u32, u: f32, v: f32, button: u8) -> Result<()> {
        let (kind, native_button) = match button {
            0 => (EVENT_LEFT_DRAGGED, MOUSE_BUTTON_LEFT),
            1 => (EVENT_RIGHT_DRAGGED, MOUSE_BUTTON_RIGHT),
            _ => (EVENT_OTHER_DRAGGED, MOUSE_BUTTON_OTHER),
        };
        self.post_mouse_event(display_id, u, v, kind, native_button)
    }

    pub fn post_mouse_button(
        &self,
        display_id: u32,
        u: f32,
        v: f32,
        button: u8,
        down: bool,
    ) -> Result<()> {
        let (kind, native_button) = match (button, down) {
            (0, true) => (EVENT_MOUSE_DOWN, MOUSE_BUTTON_LEFT),
            (0, false) => (EVENT_MOUSE_UP, MOUSE_BUTTON_LEFT),
            (1, true) => (EVENT_RIGHT_DOWN, MOUSE_BUTTON_RIGHT),
            (1, false) => (EVENT_RIGHT_UP, MOUSE_BUTTON_RIGHT),
            (_, true) => (EVENT_OTHER_DOWN, MOUSE_BUTTON_OTHER),
            (_, false) => (EVENT_OTHER_UP, MOUSE_BUTTON_OTHER),
        };
        self.post_mouse_event(display_id, u, v, kind, native_button)
    }

    /// Forward wheel or trackpad scrolling to a virtual display. Continuous
    /// trackpad deltas use pixel units; wheel deltas use line units.
    pub fn post_scroll(
        &self,
        display_id: u32,
        u: f32,
        v: f32,
        delta_x: f64,
        delta_y: f64,
        continuous: bool,
    ) -> Result<()> {
        let bounds = unsafe { CGDisplayBounds(display_id) };
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            bail!("macOS returned invalid bounds for display {display_id}");
        }
        let point = CGPoint {
            x: bounds.origin.x + u.clamp(0.0, 1.0) as f64 * bounds.size.width,
            y: bounds.origin.y + (1.0 - v.clamp(0.0, 1.0)) as f64 * bounds.size.height,
        };
        let units = if continuous { 0 } else { 1 };
        let event = unsafe {
            CGEventCreateScrollWheelEvent(
                ptr::null_mut(), units, 2,
                delta_y.round() as i32,
                delta_x.round() as i32,
                0,
            )
        };
        if event.is_null() { bail!("could not create Quartz scroll event"); }
        unsafe {
            CGEventSetLocation(event, point);
            if continuous {
                // Preserve sub-pixel trackpad deltas rather than rounding them
                // to the integer wheel fields used by traditional mice.
                CGEventSetDoubleValueField(event, FIELD_SCROLL_POINT_DELTA_AXIS1, delta_y);
                CGEventSetDoubleValueField(event, FIELD_SCROLL_POINT_DELTA_AXIS2, delta_x);
            }
            CGEventSetIntegerValueField(event, FIELD_SOURCE_USER_DATA, SYNTHETIC_TAG);
            CGEventPost(0, event);
            CFRelease(event);
        }
        Ok(())
    }

}

impl SpatialInputBackend for MacOsSpatialInput {
    fn set_enabled(&self, enabled: bool) { MacOsSpatialInput::set_enabled(self, enabled) }
    fn set_focused(&self, focused: bool) { MacOsSpatialInput::set_focused(self, focused) }
    fn try_recv(&self) -> std::result::Result<SpatialInputEvent, TryRecvError> {
        MacOsSpatialInput::try_recv(self)
    }
    fn post_mouse_move(&self, display_id: u32, u: f32, v: f32) -> Result<()> {
        MacOsSpatialInput::post_mouse_move(self, display_id, u, v)
    }
    fn post_mouse_drag(&self, display_id: u32, u: f32, v: f32, button: u8) -> Result<()> {
        MacOsSpatialInput::post_mouse_drag(self, display_id, u, v, button)
    }
    fn post_mouse_button(
        &self, display_id: u32, u: f32, v: f32, button: u8, down: bool,
    ) -> Result<()> {
        MacOsSpatialInput::post_mouse_button(self, display_id, u, v, button, down)
    }
    fn post_scroll(
        &self, display_id: u32, u: f32, v: f32,
        delta_x: f64, delta_y: f64, continuous: bool,
    ) -> Result<()> {
        MacOsSpatialInput::post_scroll(self, display_id, u, v, delta_x, delta_y, continuous)
    }
}

impl MacOsSpatialInput {
    fn post_mouse_event(
        &self,
        display_id: u32,
        u: f32,
        v: f32,
        event_type: u32,
        button: u32,
    ) -> Result<()> {
        let bounds = unsafe { CGDisplayBounds(display_id) };
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            bail!("macOS returned invalid bounds for display {display_id}");
        }
        // Quartz global coordinates use an upper-left origin and increase Y downward.
        let point = CGPoint {
            x: bounds.origin.x + u.clamp(0.0, 1.0) as f64 * bounds.size.width,
            y: bounds.origin.y + (1.0 - v.clamp(0.0, 1.0)) as f64 * bounds.size.height,
        };
        let event = unsafe { CGEventCreateMouseEvent(ptr::null_mut(), event_type, point, button) };
        if event.is_null() {
            bail!("could not create Quartz mouse event");
        }
        unsafe {
            CGEventSetIntegerValueField(event, FIELD_SOURCE_USER_DATA, SYNTHETIC_TAG);
            CGEventPost(0, event);
            CFRelease(event);
        }
        Ok(())
    }
}
