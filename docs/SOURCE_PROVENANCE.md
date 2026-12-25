# Source provenance and ownership review

## Scope

This review covers the MaxSpatial v0.25.0 source archive as supplied for the licensing pass. It includes the current Rust source tree, three Cargo manifests, README, architecture and contribution documentation, historical release notes, and existing notice/status files. It does not include an authenticated review of the complete Git commit history or the maintainer's local working copies.

## Snapshot findings

| Area | Finding | Remaining action |
|---|---|---|
| Rust source tree | No explicit third-party copyright/SPDX headers or obvious upstream source attribution were found in the inspected files. | Maintainer confirms authorship/permission for all files and historical revisions. |
| Vendored source | No separate vendored third-party source directory was present in the inspected tree. | Check Git submodules, generated code, build scripts, and release packaging if added later. |
| HID/protocol implementation | MaxSpatial contains its own Rust HID decoding/tracking implementation. Public repositories were used as technical research references. | Keep notes on factual protocol observations; do not copy code or substantial documentation without license review and attribution. |
| Native OS APIs | macOS code calls Apple frameworks through Rust bindings and uses undocumented private CoreGraphics virtual-display classes. | Follow Apple SDK/framework terms; do not redistribute proprietary SDK material. Document private API compatibility risk. |
| Rust dependencies | Direct manifest dependencies are listed in `THIRD_PARTY_NOTICES.md`. | Resolve and audit all transitive and target-specific crates before release. |
| Historical project versions | Historical notes preserve earlier internal names and feature lineage. | Review full Git history for code from earlier projects, external patches, or contributions with different terms. |

## Research repositories identified

- `https://github.com/taowen/ar-glass-lib` — MIT license visible in the repository listing. It contains Max 2 protocol research. This is recorded as a research reference, not as a source-code dependency.
- `https://github.com/xelsed/rokidmaxwmdapi` — protocol investigation repository. A clear license grant was not established during this review. Do not copy its code or documentation unless a license or permission is confirmed.
- `https://github.com/angkaworn-dotcom/rokid-spatial` — separate Swift project identified by public project listings as MIT-licensed. No Swift source was found in the MaxSpatial v0.25.0 snapshot. If any code is reused, include the required MIT notice and document the reused material.

## Maintainer declaration required

Before publishing, the individual maintainer should confirm all of the following:

1. They own the original MaxSpatial code or have sufficient rights from every author/contributor to license it under `MIT OR Apache-2.0`.
2. No source code, documentation, assets, SDK content, or other protected material was copied from a third party without compatible terms and required notices.
3. Any contributions from other people have been accepted under the project's dual-license terms or separately cleared in writing.
4. The Git history does not contain unlicensed third-party code or secrets that are absent from the current snapshot.

This file records a source inspection, not a legal certification or proof of independent creation.


## Commit and release boundary

The current snapshot has been reviewed for obvious third-party source headers and vendored source directories, but this is not a full provenance audit. The maintainer must review the complete Git history and confirm that all original code and contributions are owned or properly licensed before making the repository public or accepting external contributions. A repository commit does not replace that ownership confirmation. The resolved Cargo dependency/license audit and required third-party notices must be completed before distributing release binaries.
