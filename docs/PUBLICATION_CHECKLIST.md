# Public repository publication checklist

This checklist is intentionally separate from the v0.25.0 source preparation. Do not treat this package as legally cleared for public release until the open items are completed.

## Identity and trademark

- [ ] Search `MaxSpatial`, `Max Spatial`, and confusingly similar marks in EUIPO/TMview, WIPO, and relevant national registries.
- [ ] Review relevant goods/services, especially software (Nice Class 9) and software/technology services (Class 42).
- [ ] Check repository, package, domain, and social-handle availability.
- [ ] If material commercial use is planned, obtain a trademark professional's clearance opinion.
- [ ] Keep the Rokid independence disclaimer and use the Rokid Max 2 name only to describe compatibility.
- [ ] Do not use Rokid logos, product photography, proprietary assets, or official-looking branding without permission.

## License and code provenance

- [ ] Choose and add a project license. No license is included in this package.
- [ ] Confirm authorship and redistribution rights for every source file.
- [ ] Review reverse-engineered protocol notes and any third-party documentation for redistribution restrictions.
- [ ] Generate a complete resolved dependency/license inventory, including transitive Cargo crates.
- [ ] Add required upstream notices and license texts.

## Technical readiness

- [ ] Run `cargo fmt --all -- --check`.
- [ ] Run `cargo test --workspace`.
- [ ] Build and launch on the supported macOS environment.
- [ ] Verify HID tracking, desktop capture, virtual display lifecycle, pointer, scrolling, cross-display drag, Escape, and re-entry.
- [ ] Document private CoreGraphics virtual-display API risk and graceful fallback.
- [ ] Do not advertise Linux input/capture as implemented until tested on actual Wayland and/or X11 systems.

## Repository hygiene

- [ ] Review all files for personal data, raw HID traces, logs, local paths, and secrets.
- [ ] Review Git history before the first public push; removing a file from the latest tree does not remove it from history.
- [ ] Add a release process and signed/checksummed release artifacts if desired.
