// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The program as the operator runs it, in a temporary account: installation, update,
//! and the secret that never shows. Nothing here reaches the network.

use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_geo-lists");

/// Runs `geo-lists --config <account>/config/b2/geo-lists.toml <args>` with the account
/// as its home. Returns (success, stdout and stderr).
fn run(home: &Path, args: &[&str]) -> (bool, String) {
    let out: Output = Command::new(BIN)
        .arg("--config")
        .arg(home.join(".config/b2/geo-lists.toml"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn secret_of(home: &Path) -> String {
    std::fs::read_to_string(home.join(".config/b2/geo-lists.env"))
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("B2_LISTS_SECRET="))
        .unwrap()
        .to_owned()
}

/// E14: setup, keygen and settings never print the secret key; keygen writes the
/// public key in the settings when they have none.
#[test]
fn no_command_prints_the_secret() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let (ok, setup) = run(home, &["setup", "--files-only"]);
    assert!(ok, "{setup}");
    assert!(home
        .join(".local/share/systemd/user/geo-lists.service")
        .exists());
    // A new project: no public key yet.
    let settings = home.join(".config/b2/geo-lists.toml");
    let text: String = std::fs::read_to_string(&settings)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("public_key = "))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&settings, text).unwrap();
    let (ok, keygen) = run(home, &["keygen"]);
    assert!(ok, "{keygen}");
    let secret = secret_of(home);
    assert_eq!(secret.len(), 64);
    let (ok, again) = run(home, &["keygen"]);
    assert!(ok, "{again}");
    assert_eq!(secret_of(home), secret, "keygen never replaces a key");
    let (ok, settings_out) = run(home, &["settings"]);
    assert!(ok, "{settings_out}");
    assert!(settings_out.contains("[recommended] public_key = "));
    assert!(settings_out.contains("(file)") && settings_out.contains("(built-in)"));
    for out in [&setup, &keygen, &again, &settings_out] {
        assert!(!out.contains(&secret), "the secret is printed: {out}");
    }
    let written = std::fs::read_to_string(&settings).unwrap();
    assert_eq!(written.matches("public_key = ").count(), 1, "{written}");
    // E48: the key of the monitor is separate, and no output holds it.
    let (ok, monitor) = run(home, &["keygen", "--monitor"]);
    assert!(ok, "{monitor}");
    let env = std::fs::read_to_string(home.join(".config/b2/geo-lists.env")).unwrap();
    let monitor_secret = env
        .lines()
        .find_map(|l| l.strip_prefix("B2_MONITOR_SECRET="))
        .unwrap()
        .to_owned();
    assert_eq!(monitor_secret.len(), 64);
    assert_ne!(monitor_secret, secret);
    assert_eq!(secret_of(home), secret, "the key of the lists stays");
    let (ok, again) = run(home, &["keygen", "--monitor"]);
    assert!(ok, "{again}");
    let (_, settings_out) = run(home, &["settings"]);
    for out in [&monitor, &again, &settings_out] {
        assert!(
            !out.contains(&monitor_secret),
            "the secret is printed: {out}"
        );
        assert!(!out.contains(&secret), "the secret is printed: {out}");
    }
}

/// E24: an update keeps the settings, the token file and the working files of the
/// account (here, settings of version 0.3.0, without the new public key), and writes the
/// services again.
#[test]
fn an_update_keeps_the_account() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let config = home.join(".config/b2");
    let state = home.join(".local/state/geo-lists");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(state.join("published")).unwrap();
    let old_settings = "[[source]]\nname = \"ios\"\nplatform = \"ios\"\nurl = \"https://raw.githubusercontent.com/permissionlesstech/bitchat/refs/heads/main/relays/online_relays_gps.csv\"\n\n[[source]]\nname = \"android\"\nplatform = \"android\"\nurl = \"https://raw.githubusercontent.com/permissionlesstech/georelays/main/nostr_relays.csv\"\n\n[network]\n\n[paths]\nstate = \"~/.local/state/geo-lists\"\n\n[check]\nrotation_days = 7\n\n[publish]\nrepository = \"wvmscs/nodusretis-org\"\n\n[schedule]\ndaily_at_utc = \"05:10\"\n\n[recommended]\nrelays = [\"wss://relay001.nodusretis.org\"]\nb2_relays = [\"wss://relay001.nodusretis.org\"]\n";
    let env = "GH_TOKEN=test-token\nB2_LISTS_SECRET=\n";
    std::fs::write(config.join("geo-lists.toml"), old_settings).unwrap();
    std::fs::write(config.join("geo-lists.env"), env).unwrap();
    std::fs::write(state.join("health.json"), "{}").unwrap();
    std::fs::write(state.join("published/manifest.json"), "{}").unwrap();

    let (ok, out) = run(home, &["setup", "--files-only"]);
    assert!(ok, "{out}");
    assert!(out.contains("kept"), "{out}");
    assert_eq!(
        std::fs::read_to_string(config.join("geo-lists.toml")).unwrap(),
        old_settings
    );
    assert_eq!(
        std::fs::read_to_string(config.join("geo-lists.env")).unwrap(),
        env
    );
    assert_eq!(
        std::fs::read_to_string(state.join("health.json")).unwrap(),
        "{}"
    );
    assert!(state.join("published/manifest.json").exists());
    let service =
        std::fs::read_to_string(home.join(".local/share/systemd/user/geo-lists.service")).unwrap();
    assert!(service.contains(BIN), "{service}");
    // A setting absent from the old file takes the program's value.
    let (ok, out) = run(home, &["settings"]);
    assert!(ok, "{out}");
    assert!(out.contains("[check] limit_secs = 900 (built-in)"), "{out}");
    assert!(out.contains("[check] rotation_days = 7 (file)"), "{out}");
    assert!(!out.contains("test-token"), "{out}");
}

/// E13: the Debian package refuses `apt install` and `dpkg -i`.
#[test]
fn the_package_refuses_root_installation() {
    let preinst = Path::new(env!("CARGO_MANIFEST_DIR")).join("package/preinst");
    let out = Command::new("sh")
        .arg(&preinst)
        .arg("install")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("dpkg-deb -x"));
}

/// `status` works on a new account, before any run, and reads nothing from the network.
#[test]
fn status_before_any_run() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let (ok, setup) = run(home, &["setup", "--files-only"]);
    assert!(ok, "{setup}");
    let (ok, status) = run(home, &["status"]);
    assert!(ok, "{status}");
    assert!(status.contains("last run: never"), "{status}");
    assert!(status.contains("not tested yet 0"), "{status}");
    assert!(status.contains("retention: 0 relays"), "{status}");
}

/// `status` says when a run is in progress, or when a run stopped before its end; a second
/// run does not start while one is in progress. Only the lock on `running.txt` says that a
/// run is in progress: a live process id in the file is not enough.
#[test]
fn status_of_a_run_in_progress() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let (ok, setup) = run(home, &["setup", "--files-only"]);
    assert!(ok, "{setup}");
    let state = home.join(".local/state/geo-lists");
    std::fs::create_dir_all(&state).unwrap();
    let path = state.join("running.txt");
    // A live process that is not a run (this test), without the lock: a run that stopped.
    std::fs::write(&path, format!("{} 1800000000\n", std::process::id())).unwrap();
    let (ok, status) = run(home, &["status"]);
    assert!(ok, "{status}");
    assert!(
        status.starts_with("the run started at 2027-01-15T08:00:00Z stopped before its end"),
        "{status}"
    );
    // The lock held, as a run holds it.
    let file = std::fs::File::open(&path).unwrap();
    file.lock().unwrap();
    let (ok, status) = run(home, &["status"]);
    assert!(ok, "{status}");
    assert!(
        status.starts_with("run in progress since 2027-01-15T08:00:00Z"),
        "{status}"
    );
    let (ok, second) = run(home, &["run", "--no-push"]);
    assert!(!ok, "{second}");
    assert!(second.contains("a run is in progress since"), "{second}");
    drop(file);
    // An empty file: no run, nothing to say.
    std::fs::write(&path, "").unwrap();
    let (_, status) = run(home, &["status"]);
    assert!(status.starts_with("last run:"), "{status}");
}
