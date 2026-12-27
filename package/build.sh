#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds geo-lists for Linux servers: a static binary (musl, cargo zigbuild) for
# x86_64 and aarch64, each as a Debian package (.deb, any Debian or Ubuntu) and as a
# .tar.gz (any Linux with systemd), with SHA256SUMS. Nothing is installed as root: the
# .deb is extracted in the user's ~/.local (dpkg-deb -x), and `geo-lists setup` starts it
# as a systemd --user service. `apt install` of the .deb is refused (preinst).
# Usage: bash package/build.sh [<output directory>]
# Default output: ~/b2-releases/geo-lists/<version>/
set -euo pipefail

# The tools that make the packages. Another version is refused: the same sources give
# the same packages. Change a version here, on purpose, after a build with it.
ZIG_VERSION="0.13.0"
ZIGBUILD_VERSION="0.24.0"
# The version of Rust is in rust-toolchain.toml (rustup reads it).
# The manual pages need `nodus-man` (from the B2 sources, wvmscs/nodus-retis) in the PATH.

if [ "$(id -u)" = 0 ]; then
    echo "build.sh: not as root. Run it in a normal account." >&2
    exit 1
fi

here="$(cd "$(dirname "$0")" && pwd)"
tool="$(cd "$here/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$tool/Cargo.toml" | head -1)"
out="${1:-$HOME/b2-releases/geo-lists/$version}"
mkdir -p "$out"
cd "$tool"

# The tools, written in the build log. A tool that cannot say its version does not stop
# the display; the checks below stop the build.
echo "== tools"
{ zig version || echo "?"; } 2>&1 | sed 's/^/  zig /'
{ cargo install --list | grep -A1 '^cargo-zigbuild ' || echo "cargo-zigbuild ?"; } 2>&1 | sed 's/^/  /'
{ rustc --version || echo "rustc ?"; } 2>&1 | sed 's/^/  /'
{ rustup show active-toolchain || echo "?"; } 2>&1 | sed 's/^/  toolchain /'
{ rustup target list --installed || echo "?"; } 2>&1 | sed 's/^/  target /'

zig_found="$(zig version 2>/dev/null || true)"
if [ "$zig_found" != "$ZIG_VERSION" ]; then
    echo "build.sh: zig $ZIG_VERSION needed, found '${zig_found:-none}'." >&2
    exit 1
fi
if ! cargo install --list | grep -qx "cargo-zigbuild v$ZIGBUILD_VERSION:"; then
    echo "build.sh: cargo-zigbuild $ZIGBUILD_VERSION needed:" >&2
    echo "  cargo install --locked cargo-zigbuild --version $ZIGBUILD_VERSION" >&2
    exit 1
fi

# The tests first: no package from a program that fails its own tests.
cargo test --locked

# The manual pages (English and French), from docs/man, by nodus-man.
if ! command -v nodus-man >/dev/null; then
    echo "build.sh: nodus-man needed in the PATH (crate nodus-man of wvmscs/nodus-retis)." >&2
    exit 1
fi
man="$(mktemp -d)"
nodus-man --src "$tool/docs/man" --out "$man" --version "$version"

# The commit of the sources, shown by the program in its state file (build_info).
# Given by the caller when the sources are not a git clone (e.g. a tarball of a commit).
GEO_LISTS_COMMIT="${GEO_LISTS_COMMIT:-$(git -C "$tool" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)}"
export GEO_LISTS_COMMIT

rm -f "$out"/geo-lists[-_]* "$out/SHA256SUMS"

for triple in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
    case "$triple" in
        x86_64-*) deb_arch=amd64 ;;
        aarch64-*) deb_arch=arm64 ;;
    esac
    # --target *-linux-musl: Rust links musl targets statically by default
    # (https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes).
    # --locked: the versions of Cargo.lock, never newer ones
    # (https://doc.rust-lang.org/cargo/commands/cargo-build.html#manifest-options).
    rustup target add "$triple" >/dev/null
    cargo zigbuild --release --locked --manifest-path "$tool/Cargo.toml" --target "$triple"
    bin="$tool/target/$triple/release/geo-lists"
    # A server needs nothing more than the program: refuse a binary that needs a library.
    case "$(file -b "$bin")" in
        *"statically linked"* | *"static-pie linked"*) ;;
        *) echo "build.sh: $bin is not statically linked: $(file -b "$bin")" >&2; exit 1 ;;
    esac

    # .tar.gz: the program (it writes its user services itself), the example settings, the guide.
    t="$(mktemp -d)"
    d="$t/geo-lists-$version"
    mkdir -p "$d"
    install -m 755 "$bin" "$d/geo-lists"
    install -m 644 "$here/geo-lists.toml" "$d/"
    install -m 644 "$tool/INSTALL.fr.md" "$tool/INSTALL.md" "$d/"
    cp -R "$man/roff" "$d/man"
    tar -C "$t" -czf "$out/geo-lists-$version-linux-$deb_arch.tar.gz" "geo-lists-$version"
    rm -rf "$t"

    # .deb
    t="$(mktemp -d)"
    # Paths relative to ~/.local: dpkg-deb -x geo-lists_*.deb ~/.local
    install -D -m 755 "$bin" "$t/bin/geo-lists"
    install -D -m 644 "$here/geo-lists.toml" "$t/share/doc/geo-lists/geo-lists.toml"
    install -D -m 644 "$tool/INSTALL.fr.md" "$t/share/doc/geo-lists/INSTALL.fr.md"
    install -D -m 644 "$tool/INSTALL.md" "$t/share/doc/geo-lists/INSTALL.md"
    mkdir -p "$t/share/man"
    cp -R "$man/roff/." "$t/share/man/"
    mkdir -p "$t/DEBIAN"
    cat > "$t/DEBIAN/control" <<CONTROL
Package: geo-lists
Version: $version
Architecture: $deb_arch
Maintainer: NodusRetis <wvmscs@users.noreply.github.com>
Section: net
Priority: optional
Description: geohash relay lists for B2 (NodusRetis) nodes
 Not for apt: extract it in a user account with dpkg-deb -x <file> ~/.local, then
 run ~/.local/bin/geo-lists setup (systemd --user service, nothing as root).
 Once a day, downloads the bitchat apps' geohash relay lists, tests a seventh of
 the relays through Tor (inside the program), and publishes the lists without the
 relays that refuse B2 to the publication repository on GitHub.
CONTROL
    install -m 755 "$here/preinst" "$t/DEBIAN/preinst"
    dpkg-deb --root-owner-group --build "$t" "$out/geo-lists_${version}_${deb_arch}.deb" >/dev/null
    rm -rf "$t"
done

rm -rf "$man"
(cd "$out" && sha256sum geo-lists[-_]* > SHA256SUMS && cat SHA256SUMS)
echo "packages in $out"
