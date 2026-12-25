# Architecture overview

## Layering

### `rokid-core`

Pure Rust, platform-independent functionality: Rokid Max 2 report decoding, IMU/AHRS math, quaternion transforms, scene graph, hit testing, and normalized spatial input events. It must not depend on CoreGraphics, ScreenCaptureKit, Objective-C, HIDAPI, or compositor APIs.

### `rokid-platform`

Operating-system integration: HID device access, desktop capture, native input interception/injection, and virtual display management. Public contracts should use shared Rust types and avoid leaking native event structures.

### `maxspatial` application

Owns UI, renderer, scene orchestration, capture sessions, pointer-to-screen hit testing, and dispatches normalized events through `SpatialInputBackend`. Platform-specific adapter construction is selected with compile-time target configuration.

## Spatial input flow

1. A native adapter captures physical input while spatial mode is active.
2. The adapter emits `SpatialInputEvent` values through a bounded channel.
3. The application updates the spatial pointer and hit-tests the scene graph.
4. The application selects a target display and normalized UV coordinates.
5. The backend injects pointer, button, or scroll events into that display.
6. Escape requests exit; disabling spatial mode must release capture and restore ordinary OS input.

## Platform status

| Capability | macOS | Linux |
|---|---|---|
| Rokid Max 2 HID | HIDAPI shared-device backend | HIDAPI native backend configured; hardware validation pending |
| Desktop capture | ScreenCaptureKit | Not implemented; PipeWire planned |
| Spatial input | Quartz event tap and event posting | Not implemented; compositor-aware design required |
| Virtual displays | Experimental private CoreGraphics API | Not implemented |

## Linux design constraints

Wayland is the primary target. Global input capture/injection is intentionally not assumed to be available through a generic `evdev`/`uinput` solution: compositor policy, session permissions, and portal/libei support must be evaluated. X11 compatibility can be considered as a secondary adapter.

## Stability rules

- Preserve the validated v0.8.7 sensor-axis and roll transforms.
- Do not change AHRS gains or tracking calibration as part of input refactors.
- Keep macOS Quartz implementation details out of `rokid-core`.
- Keep the v0.23.1 validated behavior as a known-good fallback.
- Treat private virtual-display API use as experimental and isolate it behind the platform crate.
