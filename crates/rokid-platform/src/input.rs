//! Platform-neutral contract for native spatial input adapters.
//!
//! The application routes pointer hits and button state independently of the
//! operating system. Native adapters capture physical input and inject events
//! into the selected desktop/display.

use anyhow::Result;
use rokid_core::SpatialInputEvent;
use std::sync::mpsc::TryRecvError;

pub trait SpatialInputBackend: Send {
    /// Enable or disable interception of physical input.
    fn set_enabled(&self, enabled: bool);
    /// Indicate whether a desktop application has received spatial focus.
    fn set_focused(&self, focused: bool);
    /// Read the next normalized event without blocking.
    fn try_recv(&self) -> std::result::Result<SpatialInputEvent, TryRecvError>;
    /// Move the pointer to normalized display coordinates.
    fn post_mouse_move(&self, display_id: u32, u: f32, v: f32) -> Result<()>;
    /// Continue a held-button drag using native drag semantics.
    fn post_mouse_drag(&self, display_id: u32, u: f32, v: f32, button: u8) -> Result<()>;
    /// Press or release a pointer button at normalized display coordinates.
    fn post_mouse_button(
        &self, display_id: u32, u: f32, v: f32, button: u8, down: bool,
    ) -> Result<()>;
    /// Forward wheel or continuous trackpad scrolling.
    fn post_scroll(
        &self, display_id: u32, u: f32, v: f32,
        delta_x: f64, delta_y: f64, continuous: bool,
    ) -> Result<()>;
}
