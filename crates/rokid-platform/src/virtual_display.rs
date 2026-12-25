//! Experimental macOS virtual display support.
//!
//! This uses undocumented CoreGraphics Objective-C classes. It is intentionally
//! isolated from the capture backend and fails closed when the expected classes
//! or selectors are not present. Keep the display object alive for as long as
//! the virtual display should exist; dropping it asks WindowServer to remove it.

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
pub use macos::{virtual_display_api_available, MacOsVirtualDisplay};
