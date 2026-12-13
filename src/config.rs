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

/// The settings written by `geo-lists setup` when there are none yet.
pub const EXAMPLE: &str = include_str!("../package/geo-lists.toml");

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
    /// The lists the project recommends to every B2 node, signed; absent: none.
    #[serde(default)]
    pub recommended: Option<Recommended>,
}

/// The lists the project recommends (`recommended.rs`): relays of the link between B2
/// nodes, of the private messages with the bitchat apps, of a new permanent server. A list
/// left empty is not published (the nodes keep theirs).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommended {
    /// Folder of the publication repository where the signed lists go.
    pub directory: String,
    /// Relays where the signed lists are also published, through Tor.
    #[serde(default)]
    pub relays: Vec<String>,
    #[serde(default)]
    pub b2_relays: Vec<String>,
    #[serde(default)]
    pub dm_relays: Vec<String>,
    #[serde(default)]
    pub server_relays: Vec<String>,
    /// Blossom servers (`https://`, best first), for the files too large for the links.
    #[serde(default)]
    pub blossom_servers: Vec<String>,
    /// Channels proposed to the users, in the order of presentation: the link of each
    /// channel (`nodusretis://server?id=…&code=…&relay=…&name=<server>&channel=<channel>`).
    #[serde(default)]
    pub proposed_channels: Vec<String>,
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

/// The home directory of the account that runs the program.
pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .context("HOME is not set")
}

/// `$XDG_CONFIG_HOME`, else `~/.config`.
pub fn config_home() -> Result<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        Some(d) => Ok(PathBuf::from(d)),
        None => Ok(home()?.join(".config")),
    }
}

/// The settings file, in the account that runs the program: `~/.config/b2/geo-lists.toml`
/// (or under `$XDG_CONFIG_HOME`).
pub fn default_path() -> Result<PathBuf> {
    Ok(config_home()?.join("b2/geo-lists.toml"))
}

/// The token file next to the settings: `geo-lists.env`, one line `GH_TOKEN=...`, readable
/// by its owner only.
pub fn token_path(settings: &Path) -> PathBuf {
    settings.with_file_name("geo-lists.env")
}

/// The GitHub token: `GH_TOKEN` of the environment, else the `GH_TOKEN=` line of the token
/// file. `None` when neither has one.
pub fn token(settings: &Path) -> Result<Option<String>> {
    if let Ok(t) = std::env::var("GH_TOKEN") {
        if !t.trim().is_empty() {
            return Ok(Some(t.trim().to_owned()));
        }
    }
    let path = token_path(settings);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    Ok(parse_token(&text))
}

fn parse_token(text: &str) -> Option<String> {
    parse_line(text, "GH_TOKEN")
}

/// The value of the line `NAME=...` of a file of the environment.
fn parse_line(text: &str, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(prefix.as_str()))
        .map(|t| t.trim().trim_matches(|c| c == '"' || c == '\'').to_owned())
        .find(|t| !t.is_empty())
}

/// The line `name=` of the token file next to the settings; `None` when it is absent or
/// empty.
pub fn env_line(settings: &Path, name: &str) -> Result<Option<String>> {
    let path = token_path(settings);
    match std::fs::read_to_string(&path) {
        Ok(t) => Ok(parse_line(&t, name)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// Writes `name=value` in the token file next to the settings (replacing an empty line
/// of that name, or added at the end), readable by its owner only.
pub fn set_env_line(settings: &Path, name: &str, value: &str) -> Result<()> {
    let path = token_path(settings);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    let prefix = format!("{name}=");
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().starts_with(prefix.as_str()))
        .map(str::to_owned)
        .collect();
    lines.push(format!("{prefix}{value}"));
    let tmp = path.with_extension("env.new");
    std::fs::write(&tmp, lines.join("\n") + "\n").with_context(|| tmp.display().to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &path).with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(c.paths.state.starts_with("~/"), "in the account's home");
        let r = c.recommended.expect("the recommended lists");
        assert_eq!(r.directory, "lists");
        assert!(r.relays.iter().all(|u| u.starts_with("wss://")));
    }

    #[test]
    fn reads_the_token_line() {
        assert_eq!(parse_token("# comment\nGH_TOKEN=\n"), None);
        assert_eq!(
            parse_token("# comment\nGH_TOKEN=github_pat_x\n").as_deref(),
            Some("github_pat_x")
        );
        assert_eq!(parse_token("GH_TOKEN=\"abc\"").as_deref(), Some("abc"));
        assert_eq!(
            parse_line("GH_TOKEN=x\nB2_LISTS_SECRET=ab\n", "B2_LISTS_SECRET").as_deref(),
            Some("ab")
        );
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
