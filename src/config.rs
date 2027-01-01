// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings file (`package/geo-lists.toml`). Each setting has one source: its default
//! value is here, and the file shows it commented out; a line of the file replaces it.
//! A setting absent from the file (an older file, a new setting) takes the default, so an
//! update needs no change to the file. The GitHub token and the key of the lists come
//! from the token file or the environment, never from this file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use geohash_relays::directory::Platform;
use serde::Deserialize;

/// The settings written by `geo-lists setup` when there are none yet.
pub const EXAMPLE: &str = include_str!("../package/geo-lists.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_sources")]
    pub source: Vec<Source>,
    #[serde(default)]
    pub network: Network,
    #[serde(default)]
    pub paths: Paths,
    #[serde(default)]
    pub check: Check,
    #[serde(default)]
    pub publish: Publish,
    #[serde(default)]
    pub schedule: Schedule,
    /// The lists the project recommends to every B2 node, signed; absent: none.
    #[serde(default)]
    pub recommended: Option<Recommended>,
    #[serde(default)]
    pub retention: Retention,
    #[serde(default)]
    pub monitor: Monitor,
    #[serde(default)]
    pub catalogue: Catalogue,
}

/// The catalogue of relays (`catalogue.rs`): the relays known beyond the lists of the
/// apps, for the uses other than geohash.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Catalogue {
    /// Find and test relays beyond the lists of the apps.
    pub enabled: bool,
    /// Relays where the kind 10002 and 30166 events are read, through Tor.
    pub seeds: Vec<String>,
    /// Every relay of the catalogue is tested once in this many days.
    pub rotation_days: u32,
    /// The tests of the catalogue stop after this many seconds.
    pub limit_secs: u64,
    /// Candidates of each use whose retention time is measured. 0: none.
    pub measure: usize,
    /// Candidates for directory-relays that get the directory test (kind 10050). 0: none.
    pub directory_test: usize,
    /// Uses whose signed list is completed automatically. Empty: the administrator
    /// chooses.
    pub automatic: Vec<String>,
    /// Relays of an automatic list, at most, those of `[recommended]` included.
    pub automatic_size: usize,
}

/// The seeds of the catalogue: they answered kinds 10002 and 30166 on 2026-12-30.
pub const SEEDS: [&str; 6] = [
    "wss://relay001.nodusretis.org",
    "wss://relay002.nodusretis.org",
    "wss://purplepag.es",
    "wss://indexer.coracle.social",
    "wss://relay.nostr.watch",
    "wss://monitorlizard.nostr1.com",
];

impl Default for Catalogue {
    fn default() -> Self {
        Catalogue {
            enabled: false,
            seeds: SEEDS.iter().map(|s| (*s).to_owned()).collect(),
            rotation_days: 30,
            limit_secs: 900,
            measure: 0,
            directory_test: 0,
            automatic: Vec::new(),
            automatic_size: 8,
        }
    }
}

/// The NIP-66 monitor (`monitor.rs`): the verdicts published on Nostr.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Monitor {
    /// Publish the verdicts (kinds 30166, 10166, 0 and 10002).
    pub enabled: bool,
    /// Relays that receive the events, through Tor.
    pub relays: Vec<String>,
    /// Events sent per second to one relay, at most.
    pub events_per_sec: u32,
    /// The profile of the monitor key (kind 0).
    pub name: String,
    pub about: String,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor {
            enabled: false,
            relays: Vec::new(),
            events_per_sec: 1,
            name: "geo-lists".into(),
            about: "Tests Nostr relays through Tor.".into(),
        }
    }
}

/// The retention time of the relays (`retention.rs`), measured by the scan and written
/// to `retention.json` at each run.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Retention {
    /// The manifest names `retention.json`, and the file is sent with the lists.
    pub publish: bool,
}

/// The lists the project recommends (`recommended.rs`): relays of the link between B2
/// nodes, of the private messages with the bitchat apps, of a new permanent server. A list
/// left empty is not published (the nodes keep theirs).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommended {
    /// Folder of the publication repository where the signed lists go.
    #[serde(default = "default_lists_directory")]
    pub directory: String,
    /// Public key of the lists (64 hex digits): the key the nodes know (`B2_LISTS_KEY`).
    /// The program refuses to sign with a secret key that does not match it.
    #[serde(default)]
    pub public_key: Option<String>,
    /// Relays where the signed lists are also published, through Tor.
    #[serde(default)]
    pub relays: Vec<String>,
    #[serde(default)]
    pub b2_relays: Vec<String>,
    #[serde(default)]
    pub dm_relays: Vec<String>,
    #[serde(default)]
    pub server_relays: Vec<String>,
    /// Relays for the inboxes of the private messages between B2 nodes (NIP-17): each
    /// node draws 2 of them.
    #[serde(default)]
    pub inbox_relays: Vec<String>,
    /// Directories where each node also publishes the list of its inbox (kind 10050).
    /// Empty: the nodes keep their built-in directories.
    #[serde(default)]
    pub directory_relays: Vec<String>,
    /// Blossom servers (`https://`, best first), for the files too large for the links.
    #[serde(default)]
    pub blossom_servers: Vec<String>,
    /// Channels proposed to the users, in the order of presentation: the link of each
    /// channel (`nodusretis://server?id=…&code=…&relay=…&name=<server>&channel=<channel>`).
    #[serde(default)]
    pub proposed_channels: Vec<String>,
    /// Call servers of the group calls, in order: for each server, the address of its MoQ
    /// router, then the address of its access service (both `https://`).
    #[serde(default)]
    pub call_servers: Vec<[String; 2]>,
}

/// One list, as one app downloads it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Name of the list, and of its file (`<name>.csv`).
    pub name: String,
    /// The app whose rules read it: `ios` or `android`.
    pub platform: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    /// SOCKS5 address of a Tor already running; absent: Tor inside the program (Arti).
    pub tor_socks: Option<SocketAddr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paths {
    /// Working files kept between runs, never published: the apps' lists as downloaded,
    /// the relays' verdicts, the last lists sent, Tor's state. `~/` is the home directory.
    pub state: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Check {
    /// Also write a test event on every relay tested.
    pub probe: bool,
    /// Each run tests 1/`rotation_days` of the relays, so that every relay is tested once
    /// in that many runs (one run a day).
    pub rotation_days: u32,
    pub limit_secs: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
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

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Schedule {
    /// Time of the daily run, `HH:MM`, in UTC (`geo-lists serve`).
    pub daily_at_utc: String,
}

/// The two lists, exactly where each bitchat app downloads them (checked against the apps'
/// code by `tests/upstream/apps.toml`).
pub const IOS_LIST: &str =
    "https://raw.githubusercontent.com/permissionlesstech/bitchat/refs/heads/main/relays/online_relays_gps.csv";
pub const ANDROID_LIST: &str =
    "https://raw.githubusercontent.com/permissionlesstech/georelays/refs/heads/main/nostr_relays.csv";

fn default_sources() -> Vec<Source> {
    vec![
        Source {
            name: "ios".into(),
            platform: "ios".into(),
            url: IOS_LIST.into(),
        },
        Source {
            name: "android".into(),
            platform: "android".into(),
            url: ANDROID_LIST.into(),
        },
    ]
}

fn default_lists_directory() -> String {
    "lists".into()
}

impl Default for Paths {
    fn default() -> Self {
        Paths {
            state: "~/.local/state/geo-lists".into(),
        }
    }
}

impl Default for Check {
    fn default() -> Self {
        Check {
            probe: false,
            rotation_days: 7,
            limit_secs: 900,
        }
    }
}

impl Default for Publish {
    fn default() -> Self {
        Publish {
            api: "https://api.github.com".into(),
            repository: "wvmscs/nodusretis-org".into(),
            branch: "main".into(),
            directory: "geohash".into(),
            author_name: "geo-lists".into(),
            author_email: "geo-lists@users.noreply.github.com".into(),
        }
    }
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            daily_at_utc: "05:10".into(),
        }
    }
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
        if c.catalogue.rotation_days == 0 {
            bail!("[catalogue] rotation_days must be at least 1");
        }
        if let Some(r) = c
            .catalogue
            .seeds
            .iter()
            .find(|r| geohash_relays::census::relay_url(r).is_none())
        {
            bail!("[catalogue] seeds: {r} is not a public ws:// or wss:// address");
        }
        if c.catalogue.measure > 20 {
            bail!("[catalogue] measure: 20 at most (events written on the relays of other people)");
        }
        for u in &c.catalogue.automatic {
            if !crate::candidates::USES.contains(&u.as_str()) {
                bail!(
                    "[catalogue] automatic: {u} is not a use of the catalogue ({})",
                    crate::candidates::USES.join(", ")
                );
            }
            let test = if u == "directory-relays" {
                ("directory_test", c.catalogue.directory_test)
            } else {
                ("measure", c.catalogue.measure)
            };
            if test.1 == 0 {
                bail!(
                    "[catalogue] automatic: {u} needs its real test: [catalogue] {} is 0",
                    test.0
                );
            }
        }
        if !c.catalogue.automatic.is_empty() {
            if !c.catalogue.enabled {
                bail!("[catalogue] automatic needs [catalogue] enabled = true");
            }
            if c.recommended.is_none() {
                bail!("[catalogue] automatic needs a [recommended] section");
            }
            if c.catalogue.automatic_size == 0 {
                bail!("[catalogue] automatic_size must be at least 1");
            }
        }
        if c.catalogue.enabled && c.catalogue.seeds.is_empty() {
            bail!("[catalogue] enabled = true needs at least one seed");
        }
        if c.monitor.events_per_sec == 0 {
            bail!("[monitor] events_per_sec must be at least 1");
        }
        if let Some(r) = c.monitor.relays.iter().find(|r| !r.starts_with("wss://")) {
            bail!("[monitor] relays: {r} is not a wss:// address");
        }
        if c.monitor.enabled && c.monitor.relays.is_empty() {
            bail!("[monitor] enabled = true needs at least one relay in [monitor] relays");
        }
        if let Some(k) = c.recommended.as_ref().and_then(|r| r.public_key.as_deref()) {
            if k.len() != 64 || !k.chars().all(|ch| ch.is_ascii_hexdigit()) {
                bail!("[recommended] public_key: 64 hex digits expected");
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

impl Config {
    /// Every setting with its value and its source: `file` when the settings file gives
    /// it, `built-in` when the program's value applies (E25).
    pub fn origins(&self, text: &str) -> Vec<(String, String, &'static str)> {
        let table: toml::Table = toml::from_str(text).unwrap_or_default();
        let given = |section: &str, key: &str| {
            table
                .get(section)
                .and_then(|s| s.as_table())
                .is_some_and(|s| s.contains_key(key))
        };
        let from = |b: bool| if b { "file" } else { "built-in" };
        let mut out = Vec::new();
        let sources = table.contains_key("source");
        for s in &self.source {
            out.push((
                format!("[[source]] {}", s.name),
                format!("{} {}", s.platform, s.url),
                from(sources),
            ));
        }
        let mut one = |section: &str, key: &str, value: String| {
            out.push((
                format!("[{section}] {key}"),
                value,
                from(given(section, key)),
            ));
        };
        one(
            "network",
            "tor_socks",
            self.network
                .tor_socks
                .map_or("Tor inside the program".into(), |a| a.to_string()),
        );
        one("paths", "state", self.paths.state.clone());
        one(
            "check",
            "rotation_days",
            self.check.rotation_days.to_string(),
        );
        one("check", "probe", self.check.probe.to_string());
        one("check", "limit_secs", self.check.limit_secs.to_string());
        one("publish", "api", self.publish.api.clone());
        one("publish", "repository", self.publish.repository.clone());
        one("publish", "branch", self.publish.branch.clone());
        one("publish", "directory", self.publish.directory.clone());
        one("publish", "author_name", self.publish.author_name.clone());
        one("publish", "author_email", self.publish.author_email.clone());
        one(
            "schedule",
            "daily_at_utc",
            self.schedule.daily_at_utc.clone(),
        );
        one("retention", "publish", self.retention.publish.to_string());
        one("monitor", "enabled", self.monitor.enabled.to_string());
        one("monitor", "relays", format!("{:?}", self.monitor.relays));
        one(
            "monitor",
            "events_per_sec",
            self.monitor.events_per_sec.to_string(),
        );
        one("monitor", "name", self.monitor.name.clone());
        one("monitor", "about", self.monitor.about.clone());
        let k = &self.catalogue;
        one("catalogue", "enabled", k.enabled.to_string());
        one("catalogue", "seeds", format!("{:?}", k.seeds));
        one("catalogue", "rotation_days", k.rotation_days.to_string());
        one("catalogue", "limit_secs", k.limit_secs.to_string());
        one("catalogue", "measure", k.measure.to_string());
        one("catalogue", "directory_test", k.directory_test.to_string());
        one("catalogue", "automatic", format!("{:?}", k.automatic));
        one("catalogue", "automatic_size", k.automatic_size.to_string());
        if let Some(r) = &self.recommended {
            one("recommended", "directory", r.directory.clone());
            one(
                "recommended",
                "public_key",
                r.public_key.clone().unwrap_or_else(|| "none".into()),
            );
            one(
                "recommended",
                "call_servers",
                format!("{:?}", r.call_servers),
            );
        }
        out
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

/// Writes `public_key = "<hex>"` in the section `[recommended]` of the settings, when the
/// section has no such line yet. Returns whether it wrote. An existing line is never
/// changed: the key the nodes know is chosen by a person, not by the program.
pub fn set_public_key(settings: &Path, public: &str) -> Result<bool> {
    let text = std::fs::read_to_string(settings).with_context(|| settings.display().to_string())?;
    let mut out = Vec::new();
    let mut section = "";
    let mut wrote = false;
    let mut has_section = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            section = if t == "[recommended]" {
                "recommended"
            } else {
                "other"
            };
            has_section |= section == "recommended";
        } else if section == "recommended" && t.starts_with("public_key") && t.contains('=') {
            return Ok(false);
        }
        out.push(line.to_owned());
        if t == "[recommended]" {
            out.push(format!("public_key = \"{public}\""));
            wrote = true;
        }
    }
    if !has_section {
        return Ok(false);
    }
    let tmp = settings.with_extension("toml.new");
    std::fs::write(&tmp, out.join("\n") + "\n").with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, settings).with_context(|| settings.display().to_string())?;
    Ok(wrote)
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
        // E37: the monitor is off unless the administrator turns it on.
        assert!(!c.monitor.enabled);
        assert!(!Config::parse("").unwrap().monitor.enabled);
        // E51: the catalogue too, with its measures at 0 and no automatic list.
        let k = &c.catalogue;
        assert!(!k.enabled);
        assert_eq!((k.measure, k.directory_test), (0, 0));
        assert!(k.automatic.is_empty());
        assert_eq!((k.rotation_days, k.automatic_size), (30, 8));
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

    /// The template with every value shown in a `#` line given explicitly.
    fn uncommented() -> String {
        EXAMPLE
            .lines()
            .map(|l| match l.strip_prefix('#') {
                Some(rest) if rest.starts_with(|c: char| c.is_ascii_lowercase() || c == '[') => {
                    rest
                }
                _ => l,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_template_shows_the_built_in_values() {
        let text = uncommented();
        assert!(text.contains("\nrotation_days = 7\n"), "{text}");
        let given = Config::parse(&text).unwrap();
        let built_in = Config::parse(EXAMPLE).unwrap();
        assert_eq!(format!("{given:?}"), format!("{built_in:?}"));
    }

    #[test]
    fn each_setting_says_where_it_comes_from() {
        let text = "[check]\nrotation_days = 3\n";
        let c = Config::parse(text).unwrap();
        let o = c.origins(text);
        let find = |k: &str| o.iter().find(|(n, _, _)| n == k).unwrap().clone();
        assert_eq!(find("[check] rotation_days").1, "3");
        assert_eq!(find("[check] rotation_days").2, "file");
        assert_eq!(find("[check] limit_secs").2, "built-in");
        assert_eq!(find("[[source]] ios").2, "built-in");
    }

    /// E1: the built-in lists are exactly those the apps read (`tests/upstream/apps.toml`).
    #[test]
    fn the_sources_are_where_the_apps_read() {
        let apps: toml::Table =
            toml::from_str(include_str!("../tests/upstream/apps.toml")).unwrap();
        let apps = apps["app"].as_array().unwrap();
        let sources = default_sources();
        assert_eq!(apps.len(), sources.len());
        for s in &sources {
            let app = apps
                .iter()
                .find(|a| a["source"].as_str() == Some(s.name.as_str()))
                .unwrap_or_else(|| panic!("no app for {}", s.name));
            assert_eq!(app["url"].as_str(), Some(s.url.as_str()), "{}", s.name);
        }
    }

    #[test]
    fn refuses_bad_settings() {
        let example = uncommented();
        let bad = [
            ("name = \"android\"", "name = \"ios\""),
            ("name = \"android\"", "name = \"manifest\""),
            (
                "url = \"https://raw.githubusercontent.com/permissionlesstech/georelays",
                "url = \"http://raw.githubusercontent.com/permissionlesstech/georelays",
            ),
            ("platform = \"android\"", "platform = \"web\""),
            ("rotation_days = 7", "rotation_days = 0"),
            ("rotation_days = 7", "rotation_dayz = 7"),
            ("daily_at_utc = \"05:10\"", "daily_at_utc = \"25:10\""),
            ("daily_at_utc = \"05:10\"", "daily_at_utc = \"5h10\""),
            (
                "repository = \"wvmscs/nodusretis-org\"",
                "repository = \"nodusretis-org\"",
            ),
            ("public_key = \"032b", "public_key = \"zz2b"),
            ("events_per_sec = 1", "events_per_sec = 0"),
            ("relays = []", "relays = [\"ws://x\"]"),
            ("rotation_days = 30", "rotation_days = 0"),
            ("\"wss://purplepag.es\"", "\"wss://localhost\""),
            ("measure = 0", "measure = 21"),
        ];
        // E65: a wrong value of automatic is refused when the settings are read.
        let seeds = "\n# Relays where the kind 10002";
        let on = example.replace(
            &format!("enabled = false{seeds}"),
            &format!("enabled = true{seeds}"),
        );
        assert_ne!(on, example, "catalogue on");
        let with = |automatic: &str, measure: &str| {
            on.replace("automatic = []", automatic)
                .replace("measure = 0", measure)
        };
        for (automatic, measure, error) in [
            ("automatic = [\"dm-relays\"]", "measure = 5", "not a use"),
            ("automatic = [\"ios\"]", "measure = 5", "not a use"),
            ("automatic = [\"geohash\"]", "measure = 5", "not a use"),
            (
                "automatic = [\"inbox-relays\"]",
                "measure = 0",
                "measure is 0",
            ),
            (
                "automatic = [\"directory-relays\"]",
                "measure = 5",
                "directory_test is 0",
            ),
        ] {
            let e = Config::parse(&with(automatic, measure)).unwrap_err();
            assert!(format!("{e:#}").contains(error), "{automatic}: {e:#}");
        }
        let good = Config::parse(&with("automatic = [\"inbox-relays\"]", "measure = 5")).unwrap();
        assert_eq!(good.catalogue.automatic, ["inbox-relays"]);
        for (from, to) in bad {
            assert!(example.contains(from), "{from}");
            assert!(Config::parse(&example.replace(from, to)).is_err(), "{to}");
        }
        let socks = example.replace(
            "# tor_socks = \"127.0.0.1:9050\"",
            "tor_socks = \"127.0.0.1:9050\"",
        );
        assert!(Config::parse(&socks).unwrap().network.tor_socks.is_some());
    }
}
