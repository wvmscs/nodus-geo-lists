// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! `geo-lists setup`: prepares the account that runs geo-lists, without root.
//! - settings `~/.config/b2/geo-lists.toml` (the example) and token file
//!   `~/.config/b2/geo-lists.env` (`GH_TOKEN=`, readable by the account only), each written
//!   only when absent;
//! - when the package did not install the user services (`.tar.gz`), writes them to
//!   `~/.config/systemd/user/`, pointing to this program;
//! - enables and starts the daily service with `systemctl --user`.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::config;

/// Where the `.deb` puts the user services.
const PACKAGE_UNITS: &str = "/usr/lib/systemd/user";
const SERVICE: &str = include_str!("../package/geo-lists.service");
const NOW: &str = include_str!("../package/geo-lists-now.service");
/// The program's path written in the services of the package.
const PACKAGE_BIN: &str = "/usr/bin/geo-lists";
const SERVICE_NAMES: [&str; 2] = ["geo-lists.service", "geo-lists-now.service"];

/// Writes `text` to `path` unless it exists. Returns whether it wrote.
fn create(path: &Path, text: &str, mode: u32) -> Result<bool> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path);
    match file {
        Ok(mut f) => {
            f.write_all(text.as_bytes())
                .with_context(|| path.display().to_string())?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

fn say(path: &Path, written: bool) {
    let what = if written { "written" } else { "kept" };
    println!("{what}: {}", path.display());
}

/// Writes the user services to `~/.config/systemd/user/` when the package did not
/// install them. Returns the directory written, if any.
fn units(bin: &Path) -> Result<Option<PathBuf>> {
    if Path::new(PACKAGE_UNITS).join(SERVICE_NAMES[0]).exists() {
        return Ok(None);
    }
    let dir = config::config_home()?.join("systemd/user");
    std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
    let bin = bin.to_str().context("the program's path is not UTF-8")?;
    for (name, text) in SERVICE_NAMES.iter().zip([SERVICE, NOW]) {
        let path = dir.join(name);
        std::fs::write(&path, text.replace(PACKAGE_BIN, bin))
            .with_context(|| path.display().to_string())?;
    }
    Ok(Some(dir))
}

fn systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .context("systemctl")?;
    anyhow::ensure!(
        status.success(),
        "systemctl --user {} failed",
        args.join(" ")
    );
    Ok(())
}

/// `files_only`: write the files, start nothing (tests).
pub fn run(settings: &Path, files_only: bool) -> Result<()> {
    let wrote = create(settings, config::EXAMPLE, 0o644)?;
    say(settings, wrote);
    let token = config::token_path(settings);
    let wrote = create(
        &token,
        "# GitHub token of this server: Contents read/write on the publication repository\nGH_TOKEN=\n",
        0o600,
    )?;
    say(&token, wrote);
    if files_only {
        return Ok(());
    }
    let bin = std::env::current_exe().context("path of this program")?;
    if let Some(dir) = units(&bin)? {
        println!("user services written in {}", dir.display());
    }
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", SERVICE_NAMES[0]])?;
    // Starts it, or restarts it when it already runs (a new version of the program).
    systemctl(&["restart", SERVICE_NAMES[0]])?;
    println!("service geo-lists enabled and started (systemctl --user status geo-lists)");
    if config::token(settings)?.is_none() {
        println!(
            "next: put the token on the line GH_TOKEN= of {}",
            token.display()
        );
    }
    println!("check now: systemctl --user start geo-lists-now; journalctl --user -u geo-lists-now");
    println!(
        "to run without an open session: loginctl enable-linger {}",
        std::env::var("USER").unwrap_or_else(|_| "<account>".into())
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_point_to_the_program() {
        for text in [SERVICE, NOW] {
            assert!(
                text.contains(&format!("ExecStart={PACKAGE_BIN} ")),
                "{text}"
            );
            assert!(!text.contains("/etc/"), "nothing in /etc: {text}");
            assert!(!text.contains("User="), "user services: {text}");
        }
        assert!(SERVICE.contains("WantedBy=default.target"));
    }

    #[test]
    fn writes_files_once_with_private_token() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("geo-lists-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = dir.join("b2/geo-lists.toml");
        run(&settings, true).unwrap();
        let token = config::token_path(&settings);
        let mode = std::fs::metadata(&token).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), config::EXAMPLE);
        std::fs::write(&token, "GH_TOKEN=abc\n").unwrap();
        run(&settings, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&token).unwrap(),
            "GH_TOKEN=abc\n",
            "kept"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
