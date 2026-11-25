#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds geo-lists for Linux servers, on the lab: a static binary (musl, cargo zigbuild) for
# x86_64 and aarch64, each as a Debian package (.deb, any Debian or Ubuntu) and as a
# .tar.gz (any Linux with systemd), with SHA256SUMS. geo-lists runs in a user account as
# a systemd --user service (`geo-lists setup`); the .deb only puts the files in place.
# Usage: bash tools/geo-lists/package/build.sh [<output directory>]
# Default output: ~/b2-releases/geo-lists/<version>/
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
tool="$(cd "$here/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$tool/Cargo.toml" | head -1)"
out="${1:-$HOME/b2-releases/geo-lists/$version}"
mkdir -p "$out"
rm -f "$out"/geo-lists[-_]* "$out/SHA256SUMS"

for triple in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
    case "$triple" in
        x86_64-*) deb_arch=amd64 ;;
        aarch64-*) deb_arch=arm64 ;;
    esac
    rustup target add "$triple" >/dev/null 2>&1 || true
    cargo zigbuild --release --locked --manifest-path "$tool/Cargo.toml" --target "$triple"
    bin="$tool/target/$triple/release/geo-lists"

    # .tar.gz: the program (it writes its user services itself), the example settings, the guide.
    t="$(mktemp -d)"
    d="$t/geo-lists-$version"
    mkdir -p "$d"
    install -m 755 "$bin" "$d/geo-lists"
    install -m 644 "$here/geo-lists.toml" "$d/"
    install -m 644 "$tool/INSTALL.fr.md" "$tool/INSTALL.md" "$d/"
    tar -C "$t" -czf "$out/geo-lists-$version-linux-$deb_arch.tar.gz" "geo-lists-$version"
    rm -rf "$t"

    # .deb
    t="$(mktemp -d)"
    install -D -m 755 "$bin" "$t/usr/bin/geo-lists"
    install -D -m 644 "$here/geo-lists.service" "$t/usr/lib/systemd/user/geo-lists.service"
    install -D -m 644 "$here/geo-lists-now.service" "$t/usr/lib/systemd/user/geo-lists-now.service"
    install -D -m 644 "$here/geo-lists.toml" "$t/usr/share/doc/geo-lists/geo-lists.toml"
    install -D -m 644 "$tool/INSTALL.fr.md" "$t/usr/share/doc/geo-lists/INSTALL.fr.md"
    install -D -m 644 "$tool/INSTALL.md" "$t/usr/share/doc/geo-lists/INSTALL.md"
    mkdir -p "$t/DEBIAN"
    cat > "$t/DEBIAN/control" <<CONTROL
Package: geo-lists
Version: $version
Architecture: $deb_arch
Maintainer: NodusRetis <wvmscs@users.noreply.github.com>
Section: net
Priority: optional
Depends: systemd
Description: geohash relay lists for B2 (NodusRetis) nodes
 Runs in a user account (systemd --user service, set up by `geo-lists setup`).
 Once a day, downloads the bitchat apps' geohash relay lists, tests a seventh of
 the relays through Tor (inside the program), and publishes the lists without the
 relays that refuse B2 to the publication repository on GitHub.
CONTROL
    dpkg-deb --root-owner-group --build "$t" "$out/geo-lists_${version}_${deb_arch}.deb" >/dev/null
    rm -rf "$t"
done

(cd "$out" && sha256sum geo-lists[-_]* > SHA256SUMS && cat SHA256SUMS)
echo "packages in $out"
