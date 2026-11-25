// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings file (`geo-lists.example.toml`): every source, address and delay comes
//! from it, none from the code.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use geohash_relays::directory::Platform;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub source: Vec<Source>,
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    /// SOCKS5 address of Tor.
    pub tor_socks: SocketAddr,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    /// Working files kept on the lab between runs, never published: the apps' lists as
    /// downloaded, the union and every relay's last verdict. `~/` is the home directory.
    pub state: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Also write a test event on every relay checked.
    pub probe: bool,
    /// The union is checked by parts: each run checks 1/`rotation_days` of it, so that
    /// every relay is checked once in that many runs (one run a day).
    pub rotation_days: u32,
    pub limit_secs: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    /// `direct`: the lab pushes the new files to the base branch itself (a standing
    /// agreement). `pr`: one pull request, published when the owner merges it.
    pub mode: String,
    pub repository: String,
    pub base: String,
    pub directory: String,
    pub branch: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// When the daily run starts (systemd OnCalendar).
    pub run: String,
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

impl Config {
    pub fn parse(text: &str) -> Result<Config> {
        let c: Config = toml::from_str(text)?;
        if !matches!(c.publish.mode.as_str(), "direct" | "pr") {
            bail!("[publish] mode: direct or pr");
        }
        if c.check.rotation_days == 0 {
            bail!("[check] rotation_days must be at least 1");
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
            if !ok || matches!(s.name.as_str(), "union" | "health" | "manifest") {
                bail!("source name `{}`: lowercase letters, digits and `-`, not union, health or manifest", s.name);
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

    /// A setting the shell scripts need, by its `section.key` name.
    pub fn get(&self, key: &str) -> Result<String> {
        Ok(match key {
            "publish.repository" => self.publish.repository.clone(),
            "publish.base" => self.publish.base.clone(),
            "publish.directory" => self.publish.directory.clone(),
            "publish.branch" => self.publish.branch.clone(),
            "publish.mode" => self.publish.mode.clone(),
            "schedule.run" => self.schedule.run.clone(),
            "paths.state" => self.state_dir()?.display().to_string(),
            "network.tor_socks" => self.network.tor_socks.to_string(),
            other => bail!("unknown setting `{other}`"),
        })
    }
}

impl Config {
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

/// `$XDG_CONFIG_HOME/b2/geo-lists.toml`, else `~/.config/b2/geo-lists.toml`.
pub fn default_path() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d).join("b2/geo-lists.toml"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set: give --config")?;
    Ok(PathBuf::from(home).join(".config/b2/geo-lists.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../geo-lists.example.toml");

    #[test]
    fn example_is_valid() {
        let c = Config::parse(EXAMPLE).unwrap();
        assert_eq!(c.source.len(), 2);
        assert_eq!(c.source[0].platform().unwrap(), Platform::Ios);
        assert_eq!(c.source[1].platform().unwrap(), Platform::Android);
        assert_eq!(c.check.rotation_days, 7);
        assert_eq!(c.get("publish.directory").unwrap(), "geohash");
        assert!(c.get("nothing").is_err());
    }

    #[test]
    fn refuses_bad_sources() {
        let twice = EXAMPLE.replace("name = \"android\"", "name = \"ios\"");
        assert!(Config::parse(&twice).is_err());
        let reserved = EXAMPLE.replace("name = \"android\"", "name = \"union\"");
        assert!(Config::parse(&reserved).is_err());
        let http = EXAMPLE.replace(
            "url = \"https://raw.githubusercontent.com/permissionlesstech/georelays",
            "url = \"http://raw.githubusercontent.com/permissionlesstech/georelays",
        );
        assert!(Config::parse(&http).is_err());
        let platform = EXAMPLE.replace("platform = \"android\"", "platform = \"web\"");
        assert!(Config::parse(&platform).is_err());
        let never = EXAMPLE.replace("rotation_days = 7", "rotation_days = 0");
        assert!(Config::parse(&never).is_err());
        let mode = EXAMPLE.replace("mode = \"pr\"", "mode = \"push\"");
        assert!(Config::parse(&mode).is_err());
    }
}
