// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The conditions of a run, checked before it starts (`geo-lists check`, `run`, each run
//! of `serve`, and `setup` before it starts the service). A missing condition stops the
//! run with a clear message; the state file (`state.rs`) says which one.
//!
//! - `token`: a GitHub token (`GH_TOKEN=`), when the run sends;
//! - `push`: the token may write to the publication repository;
//! - `clock`: the server's clock is within [`CLOCK_SLACK`] of GitHub's (the nodes refuse
//!   a list dated in the future);
//! - `key`: with `[recommended]`, the secret key of the lists exists and matches
//!   `[recommended] public_key`;
//! - `tor`: Tor connects (checked when the run starts it, in `main.rs`).

use std::path::Path;

use crate::config::{self, Config};
use crate::{github, recommended};

/// Largest difference allowed between the server's clock and GitHub's, in seconds.
pub const CLOCK_SLACK: i64 = 300;

/// The names of the checks, in the state file (`check="..."`).
pub const NAMES: [&str; 5] = ["token", "push", "clock", "key", "tor"];

/// One condition: its name, and why it fails.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub failure: Option<String>,
}

impl Check {
    fn ok(name: &'static str) -> Check {
        Check {
            name,
            failure: None,
        }
    }

    fn failed(name: &'static str, why: String) -> Check {
        Check {
            name,
            failure: Some(why),
        }
    }

    /// The line `geo-lists check` prints.
    pub fn line(&self) -> String {
        match &self.failure {
            None => format!("ok       {}", self.name),
            Some(why) => format!("missing  {}: {why}", self.name),
        }
    }
}

/// The key: with `[recommended]`, a secret key that matches `public_key`.
pub fn key(config: &Config, settings: &Path) -> Check {
    let Some(r) = &config.recommended else {
        return Check::ok("key");
    };
    let secret = match recommended::secret(settings) {
        Ok(Some(k)) => k,
        Ok(None) => {
            return Check::failed(
                "key",
                format!(
                    "no {}= in {}: restore it from the backup, or create a new key with \
                     `geo-lists keygen` (the nodes then need a new version)",
                    recommended::SECRET,
                    config::token_path(settings).display()
                ),
            )
        }
        Err(e) => return Check::failed("key", format!("{e:#}")),
    };
    let public = recommended::public_hex(&secret);
    match r.public_key.as_deref() {
        None => Check::failed(
            "key",
            format!(
                "[recommended] has no public_key; add the line public_key = \"{public}\" in {}",
                settings.display()
            ),
        ),
        Some(k) if k.eq_ignore_ascii_case(&public) => Check::ok("key"),
        Some(k) => Check::failed(
            "key",
            format!(
                "the secret key ({}= in {}) is not the key of [recommended] public_key = \"{k}\": \
                 nothing is signed with another key",
                recommended::SECRET,
                config::token_path(settings).display()
            ),
        ),
    }
}

/// The token, its rights and the clock, from one call to GitHub.
pub async fn github(config: &Config, settings: &Path) -> Vec<Check> {
    let token = match config::token(settings) {
        Ok(t) => t,
        Err(e) => {
            let why = format!("{e:#}");
            return vec![
                Check::failed("token", why.clone()),
                Check::failed("push", why.clone()),
                Check::ok("clock"),
            ];
        }
    };
    let mut out = Vec::new();
    out.push(match &token {
        None => Check::failed(
            "token",
            format!(
                "GH_TOKEN= is empty in {}",
                config::token_path(settings).display()
            ),
        ),
        Some(_) => Check::ok("token"),
    });
    let gh = match github::GitHub::new(&config.publish, token.clone().unwrap_or_default()) {
        Ok(g) => g,
        Err(e) => {
            out.push(Check::failed("push", format!("{e:#}")));
            out.push(Check::failed("clock", format!("{e:#}")));
            return out;
        }
    };
    match gh.access().await {
        Ok(a) => {
            out.push(match (token.is_some(), a.push) {
                (true, true) => Check::ok("push"),
                (false, _) => Check::failed("push", "no token".into()),
                (true, false) => Check::failed(
                    "push",
                    format!(
                        "the token cannot write to {} (answer {}): it is wrong, expired, or \
                         lacks Contents read/write on this repository",
                        config.publish.repository, a.status
                    ),
                ),
            });
            out.push(clock(a.server_time, now()));
        }
        Err(e) => {
            let why = format!("GitHub not reached: {e:#}");
            out.push(Check::failed("push", why.clone()));
            out.push(Check::failed("clock", why));
        }
    }
    out
}

/// The checks that refuse a run. A run that sends nothing (`push` false) does not need
/// the token nor its rights; the state file still shows them as they are.
pub fn needed(checks: &[Check], push: bool) -> Vec<Check> {
    checks
        .iter()
        .filter(|c| push || !matches!(c.name, "token" | "push"))
        .cloned()
        .collect()
}

/// The clock: within [`CLOCK_SLACK`] of the server's.
pub fn clock(server: Option<i64>, local: i64) -> Check {
    match server {
        None => Check::failed("clock", "GitHub gave no Date header".into()),
        Some(s) if (s - local).abs() <= CLOCK_SLACK => Check::ok("clock"),
        Some(s) => Check::failed(
            "clock",
            format!(
                "this server's clock differs from GitHub's by {} s (at most {CLOCK_SLACK} s); \
                 set it right (e.g. systemd-timesyncd)",
                local - s
            ),
        ),
    }
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The failures, one per line; `None` when every check passed.
pub fn failures(checks: &[Check]) -> Option<String> {
    let lines: Vec<String> = checks
        .iter()
        .filter_map(|c| c.failure.as_ref().map(|w| format!("{}: {w}", c.name)))
        .collect();
    (!lines.is_empty()).then(|| lines.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_without_sending_needs_no_token() {
        let all = vec![
            Check::failed("token", "empty".into()),
            Check::failed("push", "no token".into()),
            Check::ok("clock"),
            Check::ok("key"),
        ];
        assert!(failures(&needed(&all, false)).is_none());
        assert!(failures(&needed(&all, true)).is_some());
        // The state file keeps the truth: both failures stay in the list.
        assert_eq!(all.iter().filter(|c| c.failure.is_some()).count(), 2);
    }

    #[test]
    fn the_clock_allows_five_minutes() {
        assert_eq!(clock(Some(1000), 1000 + CLOCK_SLACK).failure, None);
        assert!(clock(Some(1000), 1000 + CLOCK_SLACK + 1).failure.is_some());
        assert!(clock(Some(1000), 1000 - CLOCK_SLACK - 1).failure.is_some());
        assert!(clock(None, 1000).failure.is_some());
    }

    fn account(env: &str, public_key: Option<&str>) -> (tempfile::TempDir, Config) {
        let d = tempfile::tempdir().unwrap();
        let settings = d.path().join("geo-lists.toml");
        let mut text = config::EXAMPLE.to_owned();
        let line = text
            .lines()
            .find(|l| l.starts_with("public_key = "))
            .unwrap()
            .to_owned();
        text = match public_key {
            Some(k) => text.replace(&line, &format!("public_key = \"{k}\"")),
            None => text.replace(&line, ""),
        };
        std::fs::write(&settings, &text).unwrap();
        std::fs::write(d.path().join("geo-lists.env"), env).unwrap();
        let c = Config::parse(&text).unwrap();
        (d, c)
    }

    #[test]
    fn the_key_must_be_the_one_the_nodes_know() {
        let secret = recommended::new_secret_hex();
        let public = recommended::public_hex(&recommended::key_from_hex(&secret).unwrap());
        let env = format!("GH_TOKEN=x\n{}={secret}\n", recommended::SECRET);
        // The right key.
        let (d, c) = account(&env, Some(&public));
        assert_eq!(key(&c, &d.path().join("geo-lists.toml")).failure, None);
        // Another key: refused, nothing signed with it.
        let other = recommended::public_hex(
            &recommended::key_from_hex(&recommended::new_secret_hex()).unwrap(),
        );
        let (d, c) = account(&env, Some(&other));
        let why = key(&c, &d.path().join("geo-lists.toml")).failure.unwrap();
        assert!(why.contains("is not the key"), "{why}");
        // No public key yet (a server of an older version): the exact line to add.
        let (d, c) = account(&env, None);
        let why = key(&c, &d.path().join("geo-lists.toml")).failure.unwrap();
        assert!(why.contains(&format!("public_key = \"{public}\"")), "{why}");
        // No secret key: restore it.
        let (d, c) = account("GH_TOKEN=x\n", Some(&public));
        let why = key(&c, &d.path().join("geo-lists.toml")).failure.unwrap();
        assert!(why.contains("restore it"), "{why}");
        // The secret never appears in a message.
        for (e, k) in [(&env, Some(other.as_str())), (&env, None)] {
            let (d, c) = account(e, k);
            let why = key(&c, &d.path().join("geo-lists.toml")).failure.unwrap();
            assert!(!why.contains(&secret));
        }
    }
}
