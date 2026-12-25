# MaxSpatial

**Independent spatial desktop software for Rokid Max 2.**

MaxSpatial turns the Rokid Max 2 into a head-tracked spatial desktop with multiple virtual displays, desktop capture, and spatial pointer interaction. This project is developed independently and is not an official Rokid application.

> **Hardware scope:** Rokid Max 2 only. Other glasses are not currently supported or promised.

## Project status

- Current development milestone: **v0.25.0 — Public foundation and input abstraction**.
- macOS is the only end-to-end validated desktop platform at this stage.
- Linux support is a development target, not a completed or validated platform.
- The v0.23.1 cross-display interaction baseline was user-validated. v0.24.0 added active-screen feedback, pointer/scroll controls, and an Escape/input-release lifecycle fix; the pointer and scroll sensitivity controls were not yet tested by the user.
- The macOS virtual-display adapter uses undocumented private CoreGraphics APIs. Apple may change these APIs; this implementation is not suitable for Mac App Store distribution without a different approach.

## Features

- Rokid Max 2 USB HID sensor input and head tracking.
- Multiple spatial screens and independent desktop capture sessions.
- macOS ScreenCaptureKit desktop capture.
- Experimental macOS virtual displays.
- Spatial pointer, clicks, keyboard forwarding, wheel/trackpad scrolling, and cross-display window dragging.
- Active-screen indication and configurable pointer/scroll sensitivity.

## Architecture

```text
MaxSpatial application
  ├── spatial scene, UI, renderer, and pointer-hit routing
  ├── rokid-core       platform-independent sensor, tracking, scene, and input events
  └── rokid-platform   HID, desktop capture, and native OS adapters
        ├── macOS      HIDAPI, ScreenCaptureKit, Quartz input, virtual displays
        └── Linux      HIDAPI groundwork; capture and spatial input not implemented
```

The application consumes normalized `SpatialInputEvent` values and a `SpatialInputBackend` contract. The macOS Quartz adapter implements that contract. A Linux adapter can be added without making Quartz event types part of the shared core. Linux input injection must be designed for the compositor/security model (Wayland first); this repository does not yet claim that functionality.

## Build and run (macOS)

Requirements: Rust stable toolchain and macOS Command Line Tools. Full Xcode and Swift are not required by the current Rust/Objective-C implementation.

```sh
cargo test --workspace
cargo run --release --bin spatial-studio
```

macOS may require Screen Recording, Input Monitoring, and Accessibility permissions. Grant permissions to the application or the Terminal used to launch it, then restart.

## Known limitations

- Linux desktop capture (PipeWire) is not implemented.
- Linux spatial input backend is not implemented.
- Advanced IME behavior and drag/scroll edge cases may vary by target application.
- Virtual display creation relies on private, undocumented macOS APIs.
- Pointer sensitivity and scroll-speed controls have not yet been fully user-validated.

## Trademark and independence notice

MaxSpatial is an independent, community-developed project. It is not affiliated with, endorsed by, sponsored by, or officially connected to Rokid or Hangzhou Lingban Technology Co., Ltd. **Rokid** and **Rokid Max 2** are trademarks of their respective owner(s). These names are used only to identify the hardware for which this software is designed.

The project name MaxSpatial is a working public identity and has not received formal trademark clearance. No claim is made that the name is available for registration or exclusive use.

## License

MaxSpatial's original project code is dual-licensed under **MIT OR Apache-2.0**. You may choose either license; you do not need to comply with both. See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE).

This grant applies only to project-owned material. Third-party dependencies, trademarks, operating-system components, and any separately identified third-party material remain subject to their own terms. See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and [`docs/SOURCE_PROVENANCE.md`](docs/SOURCE_PROVENANCE.md).

The individual copyright attribution used in this repository is **moscosky** (the maintainer's public GitHub handle). The dependency audit remains a pre-release task; see [`LICENSE_STATUS.md`](LICENSE_STATUS.md).

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md). Please include macOS version, Mac hardware, Rust version, exact steps, and complete logs for build/runtime reports.

## Security

See [`SECURITY.md`](SECURITY.md) for reporting security issues.

## Development history

Historical release notes, including earlier internal project names, are preserved in [`docs/HISTORICAL_RELEASE_NOTES.md`](docs/HISTORICAL_RELEASE_NOTES.md).
