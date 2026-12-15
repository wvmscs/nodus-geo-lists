// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! `geo-lists setup`: prepares the account that runs geo-lists, without root.
//! - settings `~/.config/b2/geo-lists.toml` (the example) and token file
//!   `~/.config/b2/geo-lists.env` (`GH_TOKEN=`, readable by the account only), each written
//!   only when absent;
//! - writes the user services to `~/.local/share/systemd/user/` (`$XDG_DATA_HOME`),
//!   pointing to this program, wherever it was put (`~/.local/bin` by the guide);
//! - enables and starts the daily service with `systemctl --user`.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::config;

const SERVICE: &str = include_str!("../package/geo-lists.service");
const NOW: &str = include_str!("../package/geo-lists-now.service");
/// The program's path in the services' text, replaced by this program's path.
const TEMPLATE_BIN: &str = "%h/.local/bin/geo-lists";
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

/// `$XDG_DATA_HOME`, else `~/.local/share`.
fn data_home() -> Result<PathBuf> {
    match std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        Some(d) => Ok(PathBuf::from(d)),
        None => Ok(config::home()?.join(".local/share")),
    }
}

/// Writes the user services in `dir`, pointing to `bin`.
fn units(dir: &Path, bin: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let bin = bin.to_str().context("the program's path is not UTF-8")?;
    for (name, text) in SERVICE_NAMES.iter().zip([SERVICE, NOW]) {
        let path = dir.join(name);
        std::fs::write(&path, text.replace(TEMPLATE_BIN, bin))
            .with_context(|| path.display().to_string())?;
    }
    Ok(())
}

fn systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .context("systemctl")?;
    anyhow::ensure!(
        status.success(),
        "systemctl --user {} failed. The account needs its own session: log in to it \
         directly (ssh), not with su; or, after loginctl enable-linger, run \
         export XDG_RUNTIME_DIR=/run/user/$(id -u) then geo-lists setup again",
        args.join(" ")
    );
    Ok(())
}

/// `files_only`: write the files and the services, call no `systemctl` (tests, or an
/// account without a user session yet).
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
    let bin = std::env::current_exe().context("path of this program")?;
    let dir = data_home()?.join("systemd/user");
    units(&dir, &bin)?;
    println!("user services written in {}", dir.display());
    if files_only {
        return Ok(());
    }
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", SERVICE_NAMES[0]])?;
    println!("service geo-lists enabled; its conditions are checked now (geo-lists check)");
    println!(
        "to run without an open session: loginctl enable-linger {}",
        std::env::var("USER").unwrap_or_else(|_| "<account>".into())
    );
    Ok(())
}

/// Starts the daily service, or restarts it when it already runs (a new version of the
/// program).
pub fn start() -> Result<()> {
    systemctl(&["restart", SERVICE_NAMES[0]])?;
    println!("service geo-lists started (systemctl --user status geo-lists)");
    println!(
        "one run now: systemctl --user start geo-lists-now; journalctl --user -u geo-lists-now"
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
                text.contains(&format!("ExecStart={TEMPLATE_BIN} ")),
                "{text}"
            );
            assert!(!text.contains("/etc/"), "nothing in /etc: {text}");
            assert!(!text.contains("User="), "user services: {text}");
        }
        assert!(SERVICE.contains("WantedBy=default.target"));
    }

    #[test]
    fn services_point_to_where_the_program_is() {
        let dir = std::env::temp_dir().join(format!("geo-lists-units-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        units(&dir, Path::new("/home/geolist/.local/bin/geo-lists")).unwrap();
        for name in SERVICE_NAMES {
            let text = std::fs::read_to_string(dir.join(name)).unwrap();
            assert!(
                text.contains("ExecStart=/home/geolist/.local/bin/geo-lists "),
                "{text}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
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
