# License and provenance status

## Project license selected

The maintainer selected **MIT OR Apache-2.0** for original MaxSpatial project code. The SPDX expression is intentionally `OR`: recipients may choose either license. The three local Cargo packages inherit this expression from `[workspace.package]`.

The repository contains `LICENSE-MIT`, `LICENSE-APACHE`, and a root `LICENSE` pointer explaining the dual-license choice. The individual copyright attribution is `moscosky`, the maintainer's public GitHub handle. This is a repository attribution, not a verification of legal identity or an independent finding of ownership.

## Ownership review performed on this snapshot

- Reviewed the v0.25.0 file tree, all Rust source-file headers/comments, Cargo manifests, README, architecture notes, historical release notes, and current third-party notices.
- No explicit third-party source-code copyright header, SPDX header, or obvious pasted upstream-source attribution was found in the Rust source snapshot.
- The codebase is structured as a project-specific Rust implementation (`rokid-core`, `rokid-platform`, and `maxspatial`); the inspected snapshot does not contain Swift source or a vendored third-party source tree.
- Public projects were used as technical/protocol research references. Their existence does not establish that their code was copied, and the current source scan did not identify obvious copied source fragments. A text scan cannot prove independent authorship or establish the complete provenance of every historical change.
- The maintainer must confirm that they own or have permission to license all project code, including code from earlier private/local versions and any code they supplied or adapted. Review Git history before publishing, not just the current snapshot.

## Dependency audit status

The manifests declare direct dependencies, but this snapshot has no `Cargo.lock`, and the build environment used for this review does not have Cargo installed. Therefore no resolved dependency graph or transitive license report could be generated here. `THIRD_PARTY_NOTICES.md` records the direct manifest inventory and the exact local audit steps. `deny.toml` provides a conservative starting policy; it is not itself proof that the dependency graph passes.

Before creating a tagged binary release or distributing builds:

1. On a Cargo-enabled machine, generate and commit `Cargo.lock` for the application workspace.
2. Run `cargo-deny` against the resolved graph and review every unlicensed, unknown, disallowed, or exceptional license.
3. Include upstream notices/license texts required by dependencies in binary/source distributions.
4. Review the dependency graph for native system libraries and platform-specific licenses as well as Rust crates.
5. Confirm that no code, documentation, images, SDKs, firmware, or other assets were copied from third parties without the required rights and attribution.

See `docs/SOURCE_PROVENANCE.md`, `THIRD_PARTY_NOTICES.md`, and `docs/PUBLICATION_CHECKLIST.md`.

*This is a technical preparation and inventory, not legal advice or a legal opinion on ownership or license compatibility.*
