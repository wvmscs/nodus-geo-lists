// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings file (`package/geo-lists.toml`): every source, address, time and delay
//! comes from it, none from the code. The GitHub token comes from the environment
//! (`GH_TOKEN`), never from this file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use geohash_relays::directory::Platform;
use serde::Deserialize;

/// Where the installed package keeps its settings.
pub const SYSTEM_PATH: &str = "/etc/geo-lists/geo-lists.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub source: Vec<Source>,
    #[serde(default)]
    pub network: Network,
    pub paths: Paths,
    pub check: Check,
    pub publish: Publish,
    pub schedule: Schedule,
}

/// One list, as one app downloads it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Name of the list, and of its file (`<name>.csv`).
    pub name: String,
    /// The app whose rules read it: `ios` or `android`.
    pub platform: String,
    pub url: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    /// SOCKS5 address of a Tor already running; absent: Tor inside the program (Arti).
    pub tor_socks: Option<SocketAddr>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    /// Working files kept between runs, never published: the apps' lists as downloaded,
    /// the relays' verdicts, the last lists sent, Tor's state. `~/` is the home directory.
    pub state: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Also write a test event on every relay tested.
    pub probe: bool,
    /// Each run tests 1/`rotation_days` of the relays, so that every relay is tested once
    /// in that many runs (one run a day).
    pub rotation_days: u32,
    pub limit_secs: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    /// GitHub's API.
    pub api: String,
    pub repository: String,
    pub branch: String,
    pub directory: String,
    /// Author of the commits.
    pub author_name: String,
    pub author_email: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// Time of the daily run, `HH:MM`, in UTC (`geo-lists serve`).
    pub daily_at_utc: String,
}

impl Source {
    pub fn platform(&self) -> Result<Platform> {
        match self.platform.as_str() {
            "ios" => Ok(Platform::Ios),
            "android" => Ok(Platform::Android),
            other => bail!(
                "source {}: platform `{other}`, expected ios or android",
                self.name
            ),
        }
    }

    pub fn file(&self) -> String {
        format!("{}.csv", self.name)
    }
}

impl Schedule {
    /// (hour, minute) of the daily run.
    pub fn time(&self) -> Result<(u8, u8)> {
        let bad = || {
            anyhow::anyhow!(
                "[schedule] daily_at_utc: HH:MM expected, not `{}`",
                self.daily_at_utc
            )
        };
        let (h, m) = self.daily_at_utc.split_once(':').ok_or_else(bad)?;
        let (h, m): (u8, u8) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
        if h > 23 || m > 59 {
            return Err(bad());
        }
        Ok((h, m))
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config> {
        let c: Config = toml::from_str(text)?;
        if c.check.rotation_days == 0 {
            bail!("[check] rotation_days must be at least 1");
        }
        c.schedule.time()?;
        if !c.publish.api.starts_with("https://") {
            bail!("[publish] api: https:// address expected");
        }
        if c.publish.repository.split('/').count() != 2 {
            bail!("[publish] repository: owner/name expected");
        }
        if c.source.is_empty() {
            bail!("no [[source]]");
        }
        let mut names = std::collections::BTreeSet::new();
        for s in &c.source {
            s.platform()?;
            let ok = !s.name.is_empty()
                && s.name
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-');
            if !ok || s.name == "manifest" {
                bail!(
                    "source name `{}`: lowercase letters, digits and `-`, not manifest",
                    s.name
                );
            }
            if !names.insert(s.name.as_str()) {
                bail!("source `{}` given twice", s.name);
            }
            if !s.url.starts_with("https://") {
                bail!("source {}: https:// address expected", s.name);
            }
        }
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Config> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("settings file {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("settings file {}", path.display()))
    }

    /// `[paths] state`, with `~/` replaced by the home directory.
    pub fn state_dir(&self) -> Result<PathBuf> {
        match self.paths.state.strip_prefix("~/") {
            Some(rest) => {
                let home = std::env::var_os("HOME").context("HOME is not set")?;
                Ok(PathBuf::from(home).join(rest))
            }
            None => Ok(PathBuf::from(&self.paths.state)),
        }
    }
}

/// The settings file: `/etc/geo-lists/geo-lists.toml` when the package is installed, else
/// `$XDG_CONFIG_HOME/b2/geo-lists.toml` or `~/.config/b2/geo-lists.toml`.
pub fn default_path() -> Result<PathBuf> {
    if Path::new(SYSTEM_PATH).exists() {
        return Ok(PathBuf::from(SYSTEM_PATH));
    }
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d).join("b2/geo-lists.toml"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set: give --config")?;
    Ok(PathBuf::from(home).join(".config/b2/geo-lists.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../package/geo-lists.toml");

    #[test]
    fn example_is_valid() {
        let c = Config::parse(EXAMPLE).unwrap();
        assert_eq!(c.source.len(), 2);
        assert_eq!(c.source[0].platform().unwrap(), Platform::Ios);
        assert_eq!(c.source[1].platform().unwrap(), Platform::Android);
        assert_eq!(c.check.rotation_days, 7);
        assert_eq!(
            c.network.tor_socks, None,
            "Tor inside the program by default"
        );
        assert_eq!(c.schedule.time().unwrap(), (5, 10));
        assert_eq!(c.state_dir().unwrap(), PathBuf::from("/var/lib/geo-lists"));
    }

    #[test]
    fn refuses_bad_settings() {
        let bad = [
            ("name = \"android\"", "name = \"ios\""),
            ("name = \"android\"", "name = \"manifest\""),
            (
                "url = \"https://raw.githubusercontent.com/permissionlesstech/georelays",
                "url = \"http://raw.githubusercontent.com/permissionlesstech/georelays",
            ),
            ("platform = \"android\"", "platform = \"web\""),
            ("rotation_days = 7", "rotation_days = 0"),
            ("daily_at_utc = \"05:10\"", "daily_at_utc = \"25:10\""),
            ("daily_at_utc = \"05:10\"", "daily_at_utc = \"5h10\""),
            (
                "repository = \"wvmscs/nodusretis-org\"",
                "repository = \"nodusretis-org\"",
            ),
        ];
        for (from, to) in bad {
            assert!(EXAMPLE.contains(from), "{from}");
            assert!(Config::parse(&EXAMPLE.replace(from, to)).is_err(), "{to}");
        }
        let socks = EXAMPLE.replace(
            "# tor_socks = \"127.0.0.1:9050\"",
            "tor_socks = \"127.0.0.1:9050\"",
        );
        assert!(Config::parse(&socks).unwrap().network.tor_socks.is_some());
    }
}
