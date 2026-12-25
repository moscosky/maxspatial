//! Operating-system adapters. The sensor protocol and tracking math live in
//! `rokid-core`; this crate only handles opening and reading the HID device.

use anyhow::{bail, Context, Result};

pub mod desktop_capture;
pub mod input;
pub use input::SpatialInputBackend;
pub use desktop_capture::{default_desktop_capture_backend, DesktopCaptureBackend, DesktopCaptureDisplay, DesktopFrame};
use hidapi::{HidApi, HidDevice};

const ROKID_VID: u16 = 0x04D2;
const ROKID_PID: u16 = 0x2002;

/// Owns the HIDAPI context and an open Rokid Max 2 HID handle.
pub struct RokidMax2Hid {
    // Keep the API context alive for the lifetime of the device.
    _api: HidApi,
    device: HidDevice,
}

impl RokidMax2Hid {
    /// Open the Rokid Max 2 through the operating system's HID interface.
    ///
    /// macOS uses shared-device access, preserving the behaviour validated by
    /// v0.8.7. Linux uses hidraw through hidapi's native backend.
    pub fn open() -> Result<Self> {
        let api = HidApi::new().context("initializing HIDAPI")?;
        let found = api.device_list().any(|d| {
            d.vendor_id() == ROKID_VID && d.product_id() == ROKID_PID
        });
        if !found {
            bail!(
                "Rokid Max 2 not found ({:04x}:{:04x}). Connect the glasses over USB.",
                ROKID_VID,
                ROKID_PID
            );
        }

        let device = api
            .open(ROKID_VID, ROKID_PID)
            .context("opening Rokid Max 2 HID interface")?;

        Ok(Self { _api: api, device })
    }

    /// Read one HID report. A zero timeout drains currently queued reports.
    pub fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize> {
        self.device
            .read_timeout(buffer, timeout_ms)
            .context("reading Rokid Max 2 HID report")
    }
}

/// Experimental native virtual display management (macOS only).
#[cfg(target_os = "macos")]
pub mod virtual_display;

/// macOS global input capture and virtual-display event forwarding.
#[cfg(target_os = "macos")]
pub mod spatial_input;
