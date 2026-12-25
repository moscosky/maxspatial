//! Private CGVirtualDisplay API adapter.
//!
//! The API is undocumented and can change without notice. Selector presence is
//! checked before any private message is sent. This is still experimental:
//! runtime selector checks cannot prove ABI compatibility with future macOS.

use anyhow::{bail, Context, Result};
use objc2::{
    rc::Retained,
    runtime::{AnyClass, AnyObject},
    sel, msg_send,
};
use objc2_foundation::{NSArray, NSString};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT_DISPLAY_SERIAL: AtomicU32 = AtomicU32::new(1);

/// Owns the Objective-C CGVirtualDisplay instance. Keep this value alive while
/// the virtual monitor should remain attached to macOS.
pub struct MacOsVirtualDisplay {
    _display: Retained<AnyObject>,
    display_id: u32,
    name: String,
}

impl MacOsVirtualDisplay {
    /// Create a fixed-mode virtual display. Mode changes after creation are
    /// deliberately not supported in this first prototype.
    pub fn create(name: &str, width: u32, height: u32, refresh_hz: f64) -> Result<Self> {
        if name.trim().is_empty() {
            bail!("Virtual display name cannot be empty");
        }
        if !(640..=3840).contains(&width) || !(480..=2400).contains(&height) {
            bail!("Virtual display resolution must be between 640×480 and 3840×2400");
        }
        if !(24.0..=120.0).contains(&refresh_hz) {
            bail!("Refresh rate must be between 24 and 120 Hz");
        }

        let descriptor_cls = AnyClass::get(c"CGVirtualDisplayDescriptor")
            .context("macOS private class CGVirtualDisplayDescriptor is unavailable")?;
        let display_cls = AnyClass::get(c"CGVirtualDisplay")
            .context("macOS private class CGVirtualDisplay is unavailable")?;
        let mode_cls = AnyClass::get(c"CGVirtualDisplayMode")
            .context("macOS private class CGVirtualDisplayMode is unavailable")?;
        let settings_cls = AnyClass::get(c"CGVirtualDisplaySettings")
            .context("macOS private class CGVirtualDisplaySettings is unavailable")?;

        // Fail closed if the runtime does not expose every selector this
        // implementation intends to call.
        let descriptor_methods = [
            sel!(setName:),
            sel!(setMaxPixelsWide:),
            sel!(setMaxPixelsHigh:),
            sel!(setVendorID:),
            sel!(setProductID:),
            sel!(setSerialNum:),
        ];
        if !descriptor_cls.metaclass().responds_to(sel!(new))
            || descriptor_methods.iter().any(|s| !descriptor_cls.responds_to(*s))
            || !mode_cls.metaclass().responds_to(sel!(alloc))
            || !mode_cls.responds_to(sel!(initWithWidth:height:refreshRate:))
            || !settings_cls.metaclass().responds_to(sel!(new))
            || !settings_cls.responds_to(sel!(setModes:))
            || !settings_cls.responds_to(sel!(setHiDPI:))
            || !display_cls.metaclass().responds_to(sel!(alloc))
            || !display_cls.responds_to(sel!(initWithDescriptor:))
            || !display_cls.responds_to(sel!(applySettings:))
            || !display_cls.responds_to(sel!(displayID))
        {
            bail!("CGVirtualDisplay classes exist, but required selectors are missing; refusing to call an unknown API layout");
        }

        unsafe {
            let descriptor: Retained<AnyObject> =
                msg_send![descriptor_cls, new];
            let ns_name = NSString::from_str(name);
            let _: () = msg_send![&*descriptor, setName: &*ns_name];
            let _: () = msg_send![&*descriptor, setMaxPixelsWide: width];
            let _: () = msg_send![&*descriptor, setMaxPixelsHigh: height];

            // Stable, app-specific identifiers. Keep these stable across runs
            // so macOS can retain a consistent display arrangement.
            let _: () = msg_send![&*descriptor, setVendorID: 0x524B_u32];
            let _: () = msg_send![&*descriptor, setProductID: 0x0001_u32];
            // Every virtual monitor must have a distinct hardware identity.
            // A monotonically increasing serial avoids collisions within this
            // app process when several displays are alive simultaneously.
            let serial = NEXT_DISPLAY_SERIAL.fetch_add(1, Ordering::Relaxed);
            let _: () = msg_send![&*descriptor, setSerialNum: serial];

            let mode_alloc: *mut AnyObject = msg_send![mode_cls, alloc];
            if mode_alloc.is_null() {
                bail!("CGVirtualDisplayMode allocation failed");
            }
            // Dynamic private classes cannot use objc2's automatic retained
            // return conversion here. `init` returns a +1 object pointer;
            // convert that ownership explicitly.
            let mode_ptr: *mut AnyObject = msg_send![
                mode_alloc,
                initWithWidth: width as usize,
                height: height as usize,
                refreshRate: refresh_hz
            ];
            let mode: Retained<AnyObject> = Retained::from_raw(mode_ptr)
                .context("CGVirtualDisplayMode initializer returned nil")?;
            let modes = NSArray::from_retained_slice(&[mode]);

            let settings: Retained<AnyObject> = msg_send![settings_cls, new];
            let _: () = msg_send![&*settings, setModes: &*modes];
            let _: () = msg_send![&*settings, setHiDPI: 0_u32];

            let display_alloc: *mut AnyObject = msg_send![display_cls, alloc];
            if display_alloc.is_null() {
                bail!("CGVirtualDisplay allocation failed");
            }
            let display_ptr: *mut AnyObject =
                msg_send![display_alloc, initWithDescriptor: &*descriptor];
            let display: Retained<AnyObject> = Retained::from_raw(display_ptr)
                .context("CGVirtualDisplay initializer returned nil")?;

            let applied: bool = msg_send![&*display, applySettings: &*settings];
            if !applied {
                bail!("macOS rejected the virtual display settings");
            }

            let display_id: u32 = msg_send![&*display, displayID];
            if display_id == 0 {
                bail!("macOS created a virtual display without a valid display ID");
            }

            Ok(Self {
                _display: display,
                display_id,
                name: name.to_owned(),
            })
        }
    }

    pub fn display_id(&self) -> u32 {
        self.display_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The private API binds display lifetime to this retained object.
    /// Dropping `self` releases it; removal from WindowServer is asynchronous.
    pub fn close(self) {
        drop(self);
    }
}

impl std::fmt::Debug for MacOsVirtualDisplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacOsVirtualDisplay")
            .field("display_id", &self.display_id)
            .field("name", &self.name)
            .finish()
    }
}

/// Check class and selector availability without creating a display.
pub fn virtual_display_api_available() -> Result<()> {
    let descriptor = AnyClass::get(c"CGVirtualDisplayDescriptor")
        .context("CGVirtualDisplayDescriptor unavailable")?;
    let display = AnyClass::get(c"CGVirtualDisplay")
        .context("CGVirtualDisplay unavailable")?;
    let mode = AnyClass::get(c"CGVirtualDisplayMode")
        .context("CGVirtualDisplayMode unavailable")?;
    let settings = AnyClass::get(c"CGVirtualDisplaySettings")
        .context("CGVirtualDisplaySettings unavailable")?;

    if !descriptor.metaclass().responds_to(sel!(new))
        || !display.metaclass().responds_to(sel!(alloc))
        || !display.responds_to(sel!(initWithDescriptor:))
        || !display.responds_to(sel!(applySettings:))
        || !mode.responds_to(sel!(initWithWidth:height:refreshRate:))
        || !settings.responds_to(sel!(setModes:))
    {
        bail!("Private virtual display classes are present, but required selectors are missing");
    }
    Ok(())
}
