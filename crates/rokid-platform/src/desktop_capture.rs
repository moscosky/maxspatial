//! Platform-neutral desktop capture contract. macOS is implemented with
//! ScreenCaptureKit; Linux intentionally reports a clear not-yet-implemented
//! result until the PipeWire backend milestone.

use anyhow::Result;
use std::sync::{
    atomic::AtomicBool,
    mpsc::SyncSender,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopCaptureDisplay {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct DesktopFrame {
    pub width: u32,
    pub height: u32,
    /// Packed, top-to-bottom RGBA8 pixels.
    pub rgba: Vec<u8>,
    pub sequence: u64,
}

pub trait DesktopCaptureBackend: Send + Sync {
    fn enumerate_displays(&self) -> Result<Vec<DesktopCaptureDisplay>>;

    /// Runs until `stop` is set or capture fails. Frame delivery is bounded;
    /// implementations should drop stale frames rather than block the capture
    /// callback when the renderer is behind.
    fn capture_display(
        &self,
        display_id: u32,
        stop: &AtomicBool,
        frames: SyncSender<DesktopFrame>,
    ) -> Result<()>;
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "macos")]
pub use macos::MacOsDesktopCapture;
#[cfg(target_os = "linux")]
pub use linux::LinuxDesktopCapture;

#[cfg(target_os = "macos")]
pub fn default_desktop_capture_backend() -> Box<dyn DesktopCaptureBackend> {
    Box::new(MacOsDesktopCapture)
}

#[cfg(target_os = "linux")]
pub fn default_desktop_capture_backend() -> Box<dyn DesktopCaptureBackend> {
    Box::new(LinuxDesktopCapture)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn default_desktop_capture_backend() -> Box<dyn DesktopCaptureBackend> {
    Box::new(UnsupportedDesktopCapture)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
struct UnsupportedDesktopCapture;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl DesktopCaptureBackend for UnsupportedDesktopCapture {
    fn enumerate_displays(&self) -> Result<Vec<DesktopCaptureDisplay>> {
        anyhow::bail!("Desktop capture is not supported on this operating system")
    }

    fn capture_display(
        &self,
        _display_id: u32,
        _stop: &AtomicBool,
        _frames: SyncSender<DesktopFrame>,
    ) -> Result<()> {
        anyhow::bail!("Desktop capture is not supported on this operating system")
    }
}
