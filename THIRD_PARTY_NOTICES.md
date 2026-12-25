# Third-party notices and dependency inventory

This file records the dependency declarations visible in the v0.25.0 Cargo manifests. It is **not yet a complete resolved dependency/license audit**: this snapshot has no `Cargo.lock`, and the review environment did not have Cargo available to resolve the graph. Do not infer a dependency's exact license from this list.

## Direct Rust dependencies

| Package | Declared by | Platform / notes |
|---|---|---|
| `anyhow` | `maxspatial`, `rokid-platform` | Cross-platform |
| `bytemuck` | `maxspatial` | Cross-platform; `derive` feature |
| `eframe` | `maxspatial` | Cross-platform UI; default features disabled |
| `wgpu` | `maxspatial` | Metal on macOS and Vulkan on Linux feature selection |
| `font8x8` | `maxspatial` | Cross-platform |
| `minifb` | `maxspatial` | Cross-platform |
| `hidapi` | `rokid-platform` | macOS `macos-shared-device`; Linux `linux-native-basic-udev` |
| `objc2` | `rokid-platform` | macOS only |
| `block2` | `rokid-platform` | macOS only |
| `objc2-foundation` | `rokid-platform` | macOS only |
| `objc2-core-media` | `rokid-platform` | macOS only |
| `objc2-screen-capture-kit` | `rokid-platform` | macOS only |
| `rokid-core` | `maxspatial`, `rokid-platform` | Local workspace crate; project-owned claim to be confirmed |
| `rokid-platform` | `maxspatial` | Local workspace crate; project-owned claim to be confirmed |

## Current audit result

- Direct dependency declarations have been enumerated from the three Cargo manifests.
- Transitive dependencies, exact versions, license expressions, bundled license files, and native/system dependencies have **not** been resolved or audited in this environment.
- No dependency license text is reproduced here because the resolved packages and their license obligations have not yet been verified.
- `deny.toml` is a conservative initial allow-list. A failed check is a review item, not a reason to add a license to the allow-list without inspecting the crate's actual license and compatibility.

## Required maintainer audit (run from repository root)

Install `cargo-deny` using the official installation instructions, then run:

```sh
cargo generate-lockfile
cargo metadata --locked --format-version 1 > cargo-metadata.json
cargo tree --locked --all-features
cargo deny check
cargo deny list
```

Review every package in the generated metadata and `cargo deny` output, including target-specific, build, proc-macro, and optional dependencies. Keep `Cargo.lock` for the desktop application. Do not commit the generated `cargo-metadata.json` unless intentionally maintaining it as an audit artifact; it may be removed after review.

For each dependency, record at minimum: package name, resolved version, license expression, source URL, whether source/binary redistribution requires retaining notices, and any exceptions. For binary releases, bundle the upstream license/notice texts required by the dependencies. Re-run the audit whenever dependencies or features change.

## Native platform components

The application links to Apple platform frameworks through Rust bindings on macOS. Review Apple's applicable SDK/framework terms separately; do not copy Apple headers, SDK files, or proprietary assets into the repository. The Linux HIDAPI configuration uses native udev-related system integration; verify the distribution/runtime packaging obligations for the target Linux distributions.

## Research references are not vendored dependencies

The following public projects were identified as technical/protocol research references during development. The current MaxSpatial source snapshot did not show an obvious imported source subtree or explicit copied-code attribution from them. This is not a legal determination about their content, and any code or documentation later copied/adapted from them must be reviewed and attributed under its own terms:

- [`taowen/ar-glass-lib`](https://github.com/taowen/ar-glass-lib) — includes Rokid Max 2 HID/protocol research and an MIT license was visible in the repository listing during this review.
- [`xelsed/rokidmaxwmdapi`](https://github.com/xelsed/rokidmaxwmdapi) — protocol investigation material; a clear license grant was not established by this review. Treat its material as reference-only unless permission/license terms are confirmed.
- [`angkaworn-dotcom/rokid-spatial`](https://github.com/angkaworn-dotcom/rokid-spatial) — separate Swift implementation; public project listings identify it as MIT-licensed. No Swift source was found in this MaxSpatial snapshot. If any of its code is reused, preserve its MIT copyright and permission notice and record the reused files.

A public repository being readable does not, by itself, grant permission to copy its code or documentation. Keep reverse-engineered factual observations distinct from copied expression, source code, and documentation.
