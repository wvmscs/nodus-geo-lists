<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# A pinned Rust version for geo-lists

- Date: 2026-12-14
- Status: `proposed`.
- French version: [`2026-12-14-geo-lists-pinned-toolchain.fr.md`](2026-12-14-geo-lists-pinned-toolchain.fr.md)

## Context

Rule 3 of `AGENTS.md` forbids a pinned toolchain without a documented reason.
`tools/geo-lists` is a production program. It runs alone on a server, every day. Its
package must be built again in the same way: the same sources must give the same program.
With `stable`, the version of Rust changes every six weeks on the build machine, without a
change in the repository.

## Decision

1. `tools/geo-lists/rust-toolchain.toml` pins Rust 1.92.0, with the two musl targets of
   the packages. 1.92 is the minimum version of the workspace, and the highest
   `rust-version` of the dependencies in `tools/geo-lists/Cargo.lock`.
2. `tools/geo-lists/package/build.sh` pins zig and cargo-zigbuild. It refuses to build
   with other versions.
3. A change of one of these versions is a change of the repository, made on purpose, in a
   pull request.

## Consequences

- The pin applies only in `tools/geo-lists`. The workspace keeps `stable`.
- rustup installs Rust 1.92.0 on the build machine the first time.
