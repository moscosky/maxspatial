# Historical release notes

The entries below preserve the original development names and release history. The public project identity is now MaxSpatial. Historical names are retained for traceability and do not indicate current branding or official Rokid affiliation.

# Rokid Spatial v0.22.0 — Spatial Input Routing

This release replaces the Swift-bridge `screencapturekit` dependency used in v0.14.0/v0.14.1 with Apple's ScreenCaptureKit Objective-C API through the `objc2-screen-capture-kit` Rust bindings.

## Why this release exists

The previous capture dependency compiled a Swift bridge and attempted to link Swift compatibility libraries from a full Xcode toolchain. That was incompatible with the project's Rust-only / Command Line Tools development requirement.

The new adapter uses generated Rust Objective-C bindings (`objc2`, `block2`, and `objc2-screen-capture-kit`). It contains no Swift source, Swift package, Swift bridge, or Xcode project.

## What is retained

- Rokid Max 2 HID tracking and the established v0.8.7 orientation transforms.
- Shared `rokid-core` and `rokid-platform` architecture.
- Cross-platform `DesktopCaptureBackend` interface.
- Spatial scene graph and multi-screen entities.
- Native wgpu screen-texture renderer.
- macOS ScreenCaptureKit display enumeration and desktop frame capture.
- BGRA-to-RGBA conversion, bounded frame delivery, and 30 FPS / 1920×1080 capture cap.

Linux remains an explicit not-yet-implemented PipeWire capture backend in this release. The cross-platform interface is unchanged.

## Build on macOS

Use the existing Rust toolchain and Apple Command Line Tools. Full Xcode is not required by the Objective-C binding approach.

```bash
cargo clean
cargo test --workspace
cargo run --release
```

On first use, macOS may ask for Screen Recording permission. If it does not, enable it for the terminal or app launcher used to start Rokid Spatial, then restart the app.

## Important verification note

This archive was prepared in an environment without `cargo`/`rustc`, so it has **not** been compiled here. The Objective-C binding API was checked against the published `objc2-screen-capture-kit` 0.3.2 documentation, but the first macOS build is still the required integration check. Please send the complete first compiler output if it reports an API mismatch; do not install full Xcode or edit the dependency back to the Swift-bridge crate.


## v0.14.2.2 patch
- Adds the explicit Objective-C selector for the `SCStreamOutput` callback: `stream:didOutputSampleBuffer:ofType:`.
- Removes two compiler warnings in the macOS capture adapter.


## v0.14.2.3 — perspective-correct screen texture
The textured screen shaders now keep clip-space W equal to view-space depth. This preserves the same projected corner positions while allowing GPU perspective-correct UV interpolation, preventing the desktop image from shearing/stretching as the virtual screen is viewed at an angle.


## v0.15.0 — conservative tracking stabilization

- Startup gyro calibration now accepts only samples that pass a strict stationary gate and uses a per-axis median to reduce spike sensitivity.
- If the initial calibration window does not contain enough stationary samples, calibration waits rather than estimating bias from motion.
- Adds very slow residual gyro-bias refinement only after at least three continuous seconds of near-zero gyro and stable gravity magnitude.
- Adds 10 ms render-only quaternion smoothing. Raw AHRS state, telemetry, validated sensor mapping, camera transform, and scene transforms remain unchanged.
- No changes to the Mahony gains or the empirically validated v0.8.7 axis/roll corrections.


## v0.16.0 — spatial screen interaction

- Click a visible screen in the spatial preview to select it.
- Drag the selected screen body to move it in the preview plane.
- Drag the yellow lower-right handle to resize while preserving aspect ratio.
- Drag the green top handle horizontally to rotate around the screen's local up axis.
- Added per-screen pointer-manipulation lock.
- The interaction layer edits scene-graph transforms only; it does not modify IMU tracking, AHRS, camera smoothing, or validated orientation transforms.


## v0.17.0 — display quality and aspect handling

- Automatic source aspect ratio: when enabled, the selected spatial screen's height follows its captured source resolution while width remains user-controlled.
- Texture mapping modes: Fit (preserves the full source image and letterboxes within the virtual screen), Fill (fills the virtual screen while cropping source edges), and Stretch (maps the entire source to the full screen).
- Screen presets: 16:9, 16:10, 4:3, 21:9, and 32:9.
- Displays captured source resolution, aspect ratio, and measured capture FPS.
- GPU texture upload retains the full captured frame dimensions; linear texture sampling is retained.
- Existing capture cap remains 1920×1080; this release does not claim higher-resolution capture.


## v0.18.0 — multiple independent desktop captures

- Each spatial screen can own one independent desktop capture session.
- A physical source display can be assigned to only one spatial screen at a time.
- Up to four capture sessions can run simultaneously.
- Each session has its own worker thread, bounded one-frame channel, stop flag, frame counter, FPS measurement, and retained latest frame.
- The native wgpu renderer maintains a separate GPU texture and bind group per spatial screen, and releases textures when their capture session ends or the screen is removed.
- Per-screen source aspect ratio is applied to that screen when automatic aspect handling is enabled.
- Existing head tracking, scene geometry, screen interaction, and Fit/Fill/Stretch mapping remain unchanged.
- macOS ScreenCaptureKit is the only implemented desktop capture backend in this release; Linux capture remains unimplemented.

### v0.18.0 validation checklist

1. Create at least two spatial screens.
2. Assign physical display A to screen 1 and physical display B to screen 2.
3. Confirm both desktop images update simultaneously and remain on their assigned screens.
4. Stop screen 1 capture and confirm screen 2 continues updating.
5. Restart screen 1 with a different source display and confirm the old texture is not shown.
6. Remove a screen with an active capture and confirm its worker stops while other screens continue.
7. Change Fit/Fill/Stretch independently for each captured screen.


## v0.19.0 — scrollable control panel

- Wrapped the complete left-side control panel in a vertical egui scroll area.
- Kept the top status bar and central spatial preview outside the scroll area.
- No changes to tracking, AHRS, v0.8.7 axis transforms, capture workers, scene interaction, or rendering.

### v0.19.0 validation checklist

1. Run `cargo test --workspace`.
2. Run `cargo run --release --bin spatial-studio`.
3. Confirm the left panel scrolls from Tracking through Session controls.
4. Confirm the top bar and spatial preview remain fixed while scrolling.
5. Recheck screen selection, move/resize/rotate, lock, and desktop capture controls.


## v0.19.0 — Experimental macOS virtual display

This release adds an initial one-display prototype using the undocumented
CoreGraphics `CGVirtualDisplay` Objective-C classes. It is implemented in Rust
through `objc2`; no Swift bridge or full Xcode installation is required.

In Spatial Studio, open **Virtual display · experimental** and choose
**Create virtual display**. The first prototype creates one fixed 1920×1080
60 Hz display. Refresh the desktop source list after creation and select
`Rokid Spatial Virtual Display` for capture.

Choose **Remove virtual display** to release the retained display object.
WindowServer removal is asynchronous; refresh the source list after a short
delay. The app keeps the display object alive while the display is active.

**Important limitations:** this is a private, undocumented macOS API. Apple
may change it at any time, and this build is not suitable for Mac App Store
distribution. The prototype does not support resolution changes, HiDPI modes,
multiple virtual displays, or automatic restoration of display arrangement.
If creation fails, the app continues to work with ordinary physical displays.


## v0.19.0 first-run test

1. Unzip the package and open a terminal in the project directory.
2. Run `cargo test --workspace`.
3. Run `cargo run --release`.
4. In Spatial Studio, create the experimental virtual display.
5. Open macOS System Settings → Displays and confirm that **Rokid Spatial Virtual Display** appears.
6. Refresh the app's Desktop capture source list and check whether the virtual display is listed.
7. If listed, assign it to a spatial screen and confirm that its desktop content appears.
8. Remove the virtual display and wait a few seconds before refreshing the list. Removal from WindowServer is asynchronous.

Please report the complete compiler output if the build fails, or the app's exact status text if creation fails. Do not manually edit the source or install full Xcode.


## v0.19.1 — Objective-C initializer ownership fix

The dynamic `CGVirtualDisplayMode` and `CGVirtualDisplay` initializer calls now
receive raw Objective-C object pointers and explicitly convert their +1
ownership into `Retained<AnyObject>` with `Retained::from_raw`. This resolves
the `Retained<AnyObject>: Encode` errors reported by the v0.19.0 first build.


## v0.20.0 — Multiple virtual displays

- Supports up to four independently retained macOS virtual displays.
- Each virtual display receives a unique per-process serial number and a distinct
  display name (`Rokid Spatial Virtual 1`, etc.).
- Each display appears in macOS as a real virtual monitor and is discoverable
  through the existing ScreenCaptureKit enumeration path.
- Each display can be assigned to a separate spatial screen using the existing
  per-screen capture sessions.
- A virtual display cannot be removed while it is assigned to an active capture
  session. Stop that capture first, then remove the display.
- Removing a display releases its retained Objective-C object; WindowServer
  removal remains asynchronous, as in v0.19.1.
- The prototype remains fixed at 1920×1080 @ 60 Hz. Resolution controls,
  HiDPI configuration, persistent arrangement, and Linux virtual displays are
  not part of this milestone.

The implementation continues to use undocumented CoreGraphics private APIs.
It is experimental and may require adaptation after macOS updates.


## v0.20.0 first-run test

1. Extract this archive into a new directory.
2. Run `cargo test --workspace`.
3. Run `cargo run --release`.
4. Create two virtual displays. Confirm both appear in macOS System Settings → Displays.
5. Refresh the Desktop capture source list. Confirm both virtual displays appear with distinct names.
6. Assign each virtual display to a different spatial screen.
7. Confirm both capture sessions show live desktop content at the same time.
8. Stop one capture session. Confirm its virtual display can now be removed while the other remains active.
9. Remove the remaining display after stopping its capture.

The application currently allows up to four virtual displays and up to four
simultaneous capture sessions. Each virtual display is fixed at 1920×1080 @ 60 Hz.
The private CoreGraphics API remains experimental and undocumented.

This archive was prepared without a Rust compiler in the build environment.
Please run the workspace tests on your Mac and share the complete compiler
output if anything fails. No full Xcode installation or manual source edits
should be necessary.


## v0.20.1 — New screen sizing and placement

- New screens now use the same initial dimensions as the default screen:
  4.2 m × 2.36 m.
- Screen 2 is placed to the right of the main screen.
- Screen 3 is placed to the left.
- Further screens alternate right and left, moving outward in 4.2 m steps.
- Each screen continues to face the initial viewer position.
- Added a scene-graph unit test for initial size and alternating placement.

This changes only the initial defaults for newly added screens. Existing screens
and saved/manual transforms are not repositioned.


## v0.20.2 — Edge-to-edge desktop screen layout

- Newly added screens are now coplanar and parallel to the main screen.
- Neighboring screen edges meet exactly, using the 4.2 m screen width as center spacing.
- Screens remain in a single horizontal desktop row: Screen 2 to the right, Screen 3 to the left, then alternating outward.
- Removed the per-screen yaw that previously turned each side screen toward the viewer and created a curved arrangement.
- Added a scene-graph test that verifies edge alignment and common orientation.

Only the initial placement/orientation of newly added screens changes. Existing
screens and manually adjusted transforms are not repositioned.


## v0.20.3 — Progressive inward-curved screen layout

- Added screens now form a shallow inward curve around the initial viewer position.
- Screen 2 turns 15° inward on the right; Screen 3 mirrors it at 15° on the left.
- Screen 4 turns 30° inward on the right; Screen 5 mirrors it at 30° on the left.
- Further pairs increase by 15° per row, capped at 75° to avoid screens turning away from the viewer.
- Each new screen's center is calculated from the adjacent screen's outer edge and its own inner edge, keeping the shared 3D edges coincident.
- The change is limited to default placement of newly added screens. Existing screen transforms, head tracking, interaction, capture, and rendering paths are unchanged.
- Added geometry tests for mirrored yaw angles and exact edge-to-edge joins in world space.


## v0.20.4 — Corrected inward yaw direction

- Reversed the added-screen yaw signs so right and left screens turn toward the viewer in the observed renderer convention.
- Recalculated depth offsets with the matching sign so adjacent screen edges remain coincident in world space.
- Preserved the progressive 15-degree increments (15°, 30°, 45°...) and all tracking/interaction behavior.


## v0.20.5 — Quaternion-derived edge placement

- Fixed the failing curved-layout geometry test: new screen positions are now derived from the previous screen's actual world-space outer edge and the new screen's rotated inner edge.
- Uses the same quaternion rotation that is applied by rendering, avoiding incorrect depth offsets caused by mismatched angle-sign assumptions.
- Preserves the inward yaw sequence (right: +15°, +30°...; left: −15°, −30°...) and exact edge-to-edge joins.
- No changes to tracking, interaction, capture, or rendering behavior.


## v0.21.0 — Fullscreen Spatial Desktop output

This milestone adds the first immersive presentation mode while preserving
the existing configuration and capture workflow.

- Move the Rokid Spatial window onto the physical Rokid Max 2 display.
- Press **Enter Spatial Desktop [F11]** or F11 to enter borderless fullscreen
  on that display.
- Fullscreen mode renders the spatial scene and all active independent
  desktop capture sessions without the configuration panels or selection
  handles.
- Press **Escape** (or F11) to return to the configuration interface.
- The existing IMU tracking, scene graph, virtual-display lifecycle, capture
  workers, and per-screen texture mapping are retained.

**Scope note:** this is the fullscreen output milestone only. Mouse and
keyboard routing from the spatial surfaces into the corresponding macOS
virtual displays is not implemented yet. Do not treat this release as a
complete interactive desktop replacement until the input-routing milestone
is finished.

### v0.21.0 validation

1. Run `cargo test --workspace`.
2. Run `cargo run --release --bin spatial-studio`.
3. Create three macOS virtual displays and assign each to a different
   spatial screen using the existing controls.
4. Move the Rokid Spatial window onto the physical Rokid Max 2 display.
5. Press **Enter Spatial Desktop [F11]**.
6. Confirm the configuration panels disappear and all active desktop
   captures render across the spatial screens.
7. Press **Escape** and confirm the configuration interface returns.
8. Confirm tracking and capture sessions continue after entering and
   leaving fullscreen mode.

The app intentionally starts in configuration mode. Automatic Rokid output
detection/selection is a follow-up improvement; this first iteration uses
the display on which the user places the app window.


## v0.22.0 — Spatial Input Routing (experimental)

This release adds the first end-to-end spatial pointer and macOS input path.

- Adds 3D ray/plane hit testing for the visible spatial screens.
- Converts the pointer ray intersection to normalized per-screen UV coordinates.
- Adds a macOS active session event tap to capture physical mouse deltas and
  buttons while the fullscreen app is no longer the frontmost application.
- Forwards mouse movement and button events to the macOS virtual display
  associated with the hit spatial screen using CoreGraphics Quartz events.
- Forwards keyboard and modifier events to the focused application after a
  desktop screen has been clicked.
- Escape exits Spatial Desktop even after focus has moved to another app.
- Synthetic events are tagged to prevent the event tap from capturing its
  own forwarded events.

### macOS permissions

Input routing requires macOS privacy permissions. When entering Spatial
Desktop, the app requests Input Monitoring and Post Event access. The active
event tap also requires Accessibility permission. If the event tap cannot be
created, grant Accessibility and Input Monitoring to the app (or Terminal
when launching with Cargo) in System Settings → Privacy & Security, then
restart Rokid Spatial.

### v0.22.0 validation

1. Run `cargo test --workspace`.
2. Run `cargo run --release --bin spatial-studio`.
3. Create at least two macOS virtual displays and assign them to separate
   spatial screens.
4. Enter fullscreen Spatial Desktop on the Rokid Max 2 display.
5. Move the physical mouse. The yellow pointer should move over the spatial
   desktop and the macOS cursor should track the corresponding desktop.
6. Click inside a captured desktop, then type into a text editor. Keyboard
   input should reach the focused application.
7. Move to another spatial desktop, click a different application, and type.
8. Press Escape to return to configuration mode.

**Known experimental limitations:** this first iteration forwards basic
pointer movement and left/right/middle clicks. It does not yet implement
scroll-wheel forwarding, multi-button drag continuity across screen
boundaries, pressure/tablet input, or advanced IME composition. Input event
delivery and display coordinate scaling need validation on the target Mac.
Keep v0.20.5 and v0.21.0 as fallback builds.

This package has not been compiled on macOS in the build environment.
