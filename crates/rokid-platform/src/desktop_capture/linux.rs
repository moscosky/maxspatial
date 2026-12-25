use super::{DesktopCaptureBackend, DesktopCaptureDisplay, DesktopFrame};
use anyhow::{bail, Result};
use std::sync::{atomic::AtomicBool, mpsc::SyncSender};

pub struct LinuxDesktopCapture;

impl DesktopCaptureBackend for LinuxDesktopCapture {
    fn enumerate_displays(&self) -> Result<Vec<DesktopCaptureDisplay>> {
        bail!("Linux desktop capture is planned for the PipeWire backend milestone; the macOS ScreenCaptureKit backend is available in this release.")
    }

    fn capture_display(
        &self,
        _display_id: u32,
        _stop: &AtomicBool,
        _frames: SyncSender<DesktopFrame>,
    ) -> Result<()> {
        bail!("Linux PipeWire capture is not implemented in v0.14.2")
    }
}
