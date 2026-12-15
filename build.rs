// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The commit of the sources, given by `package/build.sh` in `GEO_LISTS_COMMIT`. The
//! program shows it with `--version` and in its state file. Without it: `unknown`.

fn main() {
    println!("cargo:rerun-if-env-changed=GEO_LISTS_COMMIT");
    let commit = std::env::var("GEO_LISTS_COMMIT")
        .ok()
        .filter(|c| !c.is_empty() && c.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=GEO_LISTS_COMMIT={commit}");
    println!(
        "cargo:rustc-env=GEO_LISTS_VERSION={} {commit}",
        std::env::var("CARGO_PKG_VERSION").unwrap()
    );
}
