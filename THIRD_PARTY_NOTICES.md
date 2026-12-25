# Third-party dependency inventory (preliminary)

This is a source-level inventory of direct dependencies declared in the current Cargo manifests. It is **not** a complete license audit. Transitive dependencies and exact license texts must be verified from the resolved Cargo dependency graph before public release.

## Application (`apps/maxspatial/Cargo.toml`)

- `anyhow`
- `bytemuck`
- `eframe` (with egui/wgpu integration features)
- `wgpu`
- `font8x8`
- `minifb`
- local crates `rokid-core` and `rokid-platform`

## Platform (`crates/rokid-platform/Cargo.toml`)

- `anyhow`
- `hidapi` (macOS shared-device and Linux native/udev target configurations)
- `objc2` (macOS)
- `block2` (macOS)
- `objc2-foundation` (macOS)
- `objc2-core-media` (macOS)
- `objc2-screen-capture-kit` (macOS)

## Core (`crates/rokid-core/Cargo.toml`)

No external dependencies are declared.

## Required release audit

On a machine with Cargo available, generate and review the resolved dependency list and license metadata (including transitive crates). Confirm license compatibility, include required notices, and preserve upstream copyright/license texts where required. No dependency license is asserted by this preliminary inventory.
