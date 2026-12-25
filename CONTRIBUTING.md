# Contributing to MaxSpatial

Thanks for your interest. MaxSpatial currently targets Rokid Max 2 only.

## Before opening an issue

- Search existing issues for duplicates.
- Include macOS version, Mac model/Apple silicon generation, Rust version (`rustc --version`), and the exact MaxSpatial version.
- Include complete command output and reproducible steps. Redact personal paths, usernames, device identifiers, and private information.

## Development checks

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo run --release --bin spatial-studio
```

## Design guidelines

- Keep tracking math, scene geometry, and normalized input events platform-independent.
- Put OS APIs behind `rokid-platform` adapters.
- Do not alter the validated sensor mapping or AHRS behavior without dedicated measurements and regression tests.
- Do not claim Linux support until capture, input, and runtime behavior have been tested on real Linux hardware/compositors.
- Do not add proprietary Rokid assets, logos, firmware, or SDK material without confirming redistribution rights.

## Pull requests

Explain the user-visible change, affected platforms, tests run, and any untested behavior. For macOS private API changes, document compatibility risks and graceful failure behavior.
