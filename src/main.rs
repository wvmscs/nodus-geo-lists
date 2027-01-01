// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! `geo-lists`: keeps the geohash relay lists that B2 nodes read from
//! wvmscs/nodusretis-org. Runs on a server dedicated to it, from its settings file, with
//! Tor inside the program (or a Tor already running), never directly.
//!
//! A run, every day at the time of the settings (`serve`) or once (`run`):
//! 1. downloads each app's list, when the app would take it (else the previous one stays,
//!    as the app keeps it);
//! 2. tests a part of the relays (1/`rotation_days`, new or moved relays first, then those
//!    tested longest ago) with A6 of geohash-relays; every relay's last verdict is kept;
//! 3. writes each app's list without the relays that refuse B2, and `manifest.json`;
//! 4. signs the lists the project recommends and the manifest (`[recommended]`,
//!    `recommended.rs`);
//! 5. sends them to the publication repository as one commit when they changed, and the
//!    signed lists to the relays of `[recommended]`, through Tor.
//!
//! After step 2, the scan also measures how long the relays keep an event of each class
//! (`retention.rs`): `retention.json`, written at step 3.

mod automatic;
mod candidates;
mod catalogue;
mod checks;
mod config;
mod github;
mod lists;
mod monitor;
mod probe;
mod recommended;
mod retention;
mod setup;
mod state;
mod status;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use geohash_relays::directory::{Platform, RelayDirectory};
use geohash_relays_net::arti::Arti;
use geohash_relays_net::connector::{Connector, Socks5};
use time::format_description::well_known::Rfc3339;

use config::Config;
use lists::{CheckEntry, Health, ListEntry, Manifest, RelayHealth};

#[derive(Parser)]
#[command(
    version = env!("GEO_LISTS_VERSION"),
    about = "Geohash relay lists for B2 nodes, kept on wvmscs/nodusretis-org"
)]
struct Cli {
    /// Settings file (default: ~/.config/b2/geo-lists.toml; the token file
    /// geo-lists.env sits next to it).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run every day at [schedule] daily_at_utc (the service of the package).
    Serve,
    /// One run now.
    Run {
        /// Prepare the lists without sending them (they stay in <state>/published).
        #[arg(long)]
        no_push: bool,
    },
    /// Check the settings file and say where things are.
    Settings,
    /// The state of the service in a few lines: runs, checks, relays tested and waiting,
    /// retention time measured. Reads the working files only.
    Status,
    /// The candidates of the catalogue for a use (b2-relays, inbox-relays,
    /// directory-relays, server-relays), best first. Reads the working files only.
    Candidates {
        /// The use: the name of a signed list.
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(candidates::USES))]
        r#use: String,
        /// Also the relays left out, with the reason.
        #[arg(long)]
        why: bool,
    },
    /// Check the conditions of a run (token and its rights, clock, key of the lists, Tor)
    /// without running; exit 1 when one is missing.
    Check,
    /// Create the key of the recommended lists (B2_LISTS_SECRET= in the token file) when
    /// there is none, and print its public key: B2_LISTS_KEY of the nodes.
    Keygen {
        /// Create the key of the NIP-66 monitor instead (B2_MONITOR_SECRET=), and print its
        /// public key.
        #[arg(long)]
        monitor: bool,
    },
    /// Prepare this account (no root): settings and token files when absent, the user
    /// services, then start the daily service with systemctl --user.
    Setup {
        /// Only write the settings and token files.
        #[arg(long)]
        files_only: bool,
    },
}

/// What the state directory remembers of a source.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Upstream {
    name: String,
    source: String,
    sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused_upstream: Option<String>,
}

const STATE: &str = "state.json";
/// The outcome of the last run: `ok`, or `failed:` and the error.
const LAST_RUN: &str = "last-run.txt";
/// The run in progress: its process id and its start (Unix time). Removed at its end.
const RUNNING: &str = "running.txt";

/// The run of `running.txt`: (process id, start), and whether it is in progress. The run
/// holds a lock on the file that the kernel releases when its process ends, whatever the
/// way out: a file that is not locked is not a run in progress, whatever process id it
/// names.
fn running(state: &Path) -> Option<(u32, i64, bool)> {
    let path = state.join(RUNNING);
    let file = std::fs::File::open(&path).ok()?;
    let in_progress = match file.try_lock_shared() {
        Ok(()) => false,
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => return None,
    };
    let text = std::fs::read_to_string(&path).ok()?;
    let mut it = text.split_whitespace();
    let pid: u32 = it.next()?.parse().ok()?;
    let start: i64 = it.next()?.parse().ok()?;
    Some((pid, start, in_progress))
}

/// The lock of the run in progress, on `running.txt`. At the end of the run the file is
/// emptied, then the lock is released.
struct RunMark(std::fs::File);

impl RunMark {
    /// Takes the lock, or says which run holds it.
    fn take(state: &Path) -> Result<RunMark> {
        use std::io::Write as _;
        let path = state.join(RUNNING);
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|| path.display().to_string())?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                let since = running(state)
                    .map(|(pid, start, _)| format!(" since {} (process {pid})", rfc3339(start)))
                    .unwrap_or_default();
                anyhow::bail!("a run is in progress{since}; this run is not done");
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(e).with_context(|| path.display().to_string())
            }
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        file.set_len(0)?;
        file.write_all(format!("{} {now}\n", std::process::id()).as_bytes())
            .with_context(|| path.display().to_string())?;
        Ok(RunMark(file))
    }
}

impl Drop for RunMark {
    fn drop(&mut self) {
        let _ = self.0.set_len(0);
    }
}
const UPSTREAM: &str = "upstream";
const PUBLISHED: &str = "published";
/// SHA-256 of the last files sent.
const SENT: &str = "published.sent";
/// The signed lists, ready to send (never the secret key).
const SIGNED: &str = "published-lists";

fn now() -> String {
    time::OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("0 ns is valid")
        .format(&Rfc3339)
        .expect("RFC 3339 formats a UTC time")
}

fn read_opt(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// Writes `text` unless the file already holds it. Returns whether it wrote.
fn write_if_changed(path: &Path, text: &str) -> Result<bool> {
    if read_opt(path)?.as_deref() == Some(text) {
        return Ok(false);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, path).with_context(|| path.display().to_string())?;
    Ok(true)
}

fn read_manifest(dir: &Path) -> Result<Option<Manifest>> {
    let Some(text) = read_opt(&dir.join(lists::MANIFEST))? else {
        return Ok(None);
    };
    let m: Manifest = serde_json::from_str(&text).context("manifest.json")?;
    if m.schema != lists::SCHEMA {
        bail!(
            "manifest.json: schema {}, this tool writes {}",
            m.schema,
            lists::SCHEMA
        );
    }
    Ok(Some(m))
}

fn read_health(state: &Path) -> Result<Option<Health>> {
    match read_opt(&state.join(lists::HEALTH))? {
        Some(text) => Ok(Some(serde_json::from_str(&text).context("health.json")?)),
        None => Ok(None),
    }
}

fn read_state(state: &Path) -> Result<Vec<Upstream>> {
    match read_opt(&state.join(STATE))? {
        Some(text) => serde_json::from_str(&text).context("state.json"),
        None => Ok(Vec::new()),
    }
}

/// Tor: the one of the settings (SOCKS), else inside the program (Arti), its state in
/// `<state>/tor`.
async fn tor(config: &Config, state: &Path) -> Result<Arc<dyn Connector>> {
    if let Some(addr) = config.network.tor_socks {
        let socks = Socks5::new(addr);
        socks.check().await?;
        return Ok(Arc::new(socks));
    }
    let dir = state.join("tor");
    std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
    println!("starting Tor inside the program");
    Ok(Arc::new(Arti::bootstrap(&dir).await?))
}

/// Returns the relays read from each list: (name, count).
async fn fetch(config: &Config, state: &Path, tor: &dyn Connector) -> Result<Vec<(String, usize)>> {
    let upstream_dir = state.join(UPSTREAM);
    std::fs::create_dir_all(&upstream_dir).with_context(|| upstream_dir.display().to_string())?;
    // Every list first: a network failure stops the run before anything is written.
    let mut downloaded = Vec::new();
    for s in &config.source {
        let csv = geohash_relays_net::lists::fetch(&s.url, tor)
            .await
            .with_context(|| format!("{}: {}", s.name, s.url))?;
        downloaded.push(csv);
    }
    let mut remembered = Vec::new();
    let mut dirs: Vec<(String, RelayDirectory)> = Vec::new();
    for (s, fresh) in config.source.iter().zip(downloaded) {
        let platform: Platform = s.platform()?;
        let path = upstream_dir.join(s.file());
        let refused = match lists::check(&fresh, platform) {
            Ok(_) => {
                write_if_changed(&path, &fresh)?;
                None
            }
            Err(why) => {
                println!(
                    "{}: the newest list is refused ({why}), the previous one is kept",
                    s.name
                );
                Some(why)
            }
        };
        let csv = read_opt(&path)?.with_context(|| format!("{}: no valid list yet", s.name))?;
        let dir = lists::check(&csv, platform)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("{}: kept copy", s.name))?;
        println!("{}: {} relays", s.name, dir.len());
        remembered.push(Upstream {
            name: s.name.clone(),
            source: s.url.clone(),
            sha256: lists::sha256_hex(csv.as_bytes()),
            refused_upstream: refused,
        });
        dirs.push((s.name.clone(), dir));
    }
    let named: Vec<(&str, &RelayDirectory)> = dirs.iter().map(|(n, d)| (n.as_str(), d)).collect();
    let union = lists::union(&named);
    write_if_changed(&state.join(lists::UNION), &lists::union_csv(&union))?;
    println!("{} relays in all", union.len());
    let mut json = serde_json::to_string_pretty(&remembered)?;
    json.push('\n');
    write_if_changed(&state.join(STATE), &json)?;
    Ok(dirs.iter().map(|(n, d)| (n.clone(), d.len())).collect())
}

/// Returns the relays tested and accepted by A6, with the proof of work (NIP-13) of their
/// NIP-11 document.
async fn check(
    config: &Config,
    state: &Path,
    tor: Arc<dyn Connector>,
) -> Result<std::collections::BTreeMap<String, u32>> {
    let csv = read_opt(&state.join(lists::UNION))?.context("no list yet: run fetch first")?;
    let union: Vec<lists::UnionRelay> = RelayDirectory::parse(&csv, Platform::Ios)
        .relays()
        .iter()
        .map(|r| lists::UnionRelay {
            url: r.url.clone(),
            lat: r.lat,
            lon: r.lon,
            lists: Default::default(),
        })
        .collect();
    let old = read_health(state)?;
    let days = config.check.rotation_days;
    let batch = lists::plan(&union, old.as_ref(), days);
    println!(
        "testing {} of {} relays through Tor (1/{days}){}",
        batch.len(),
        union.len(),
        if config.check.probe {
            ", with a test event each"
        } else {
            ""
        }
    );
    let probe::Run {
        prober,
        complete,
        documents,
    } = probe::run(
        batch,
        tor,
        config.check.probe,
        Duration::from_secs(config.check.limit_secs),
    )
    .await;
    if !complete {
        println!("time limit reached: relays without an answer are marked unknown");
    }
    let checked_at = now();
    let place: std::collections::BTreeMap<&str, (f64, f64)> = union
        .iter()
        .map(|u| (u.url.as_str(), (u.lat, u.lon)))
        .collect();
    let fresh: Vec<RelayHealth> = prober
        .qualification()
        .verdicts
        .iter()
        .map(|(url, v)| {
            let state = verdict_state(v, prober.nip11_of(url).is_some());
            let describe = |f: &geohash_relays::a6::Finding| format!("{} {f:?}", f.requirement());
            let (lat, lon) = place.get(url.as_str()).copied().unwrap_or_default();
            let found = probe::found(
                v,
                prober.nip11_of(url),
                documents.get(url).map(String::as_str),
            );
            RelayHealth {
                url: url.clone(),
                lat,
                lon,
                checked_at: checked_at.clone(),
                probe: config.check.probe,
                state: state.into(),
                refusals: v.refusals.iter().map(describe).collect(),
                warnings: v.warnings.iter().map(describe).collect(),
                requirements: found.requirements,
                nips: found.nips,
                write_test: found.write_test,
                max_message_length: prober.nip11_of(url).and_then(|n| n.max_message_length),
            }
        })
        .collect();
    let accepted = fresh
        .iter()
        .filter(|h| h.state != "refused")
        .map(|h| {
            let pow = prober.nip11_of(&h.url).map_or(0, |n| n.min_pow_difficulty);
            (h.url.clone(), pow)
        })
        .collect();
    let report = lists::merge(&union, old.as_ref(), fresh, &checked_at, days);
    write_if_changed(&state.join(lists::HEALTH), &report.to_json())?;
    println!(
        "usable {}, refused {}, no answer {}, not tested yet {}",
        report.count("usable"),
        report.count("refused"),
        report.count("unknown"),
        union.len() - report.relays.len()
    );
    Ok(accepted)
}

/// The state of a relay after its test: `refused`, `usable`, or `unknown` (no NIP-11
/// document and no probe result).
fn verdict_state(v: &geohash_relays::a6::Verdict, has_document: bool) -> &'static str {
    if !v.usable() {
        "refused"
    } else if v.probed || has_document {
        "usable"
    } else {
        "unknown"
    }
}

/// The relays of the union of the geohash lists (normalised).
fn union_urls(state: &Path) -> Result<std::collections::BTreeSet<String>> {
    let csv = read_opt(&state.join(lists::UNION))?.unwrap_or_default();
    Ok(RelayDirectory::parse(&csv, Platform::Ios)
        .relays()
        .iter()
        .map(|r| r.url.clone())
        .collect())
}

/// Every relay of `[recommended]` (normalised).
fn recommended_urls(config: &Config) -> std::collections::BTreeSet<String> {
    let Some(r) = &config.recommended else {
        return Default::default();
    };
    [
        &r.b2_relays,
        &r.dm_relays,
        &r.server_relays,
        &r.inbox_relays,
        &r.directory_relays,
    ]
    .into_iter()
    .flatten()
    .filter_map(|u| geohash_relays::directory::normalize_url(u))
    .collect()
}

/// The catalogue step (`catalogue.rs`): reads the seeds, then tests 1/`rotation_days` of
/// the relays outside the geohash lists, within `limit_secs`. It writes only
/// `catalogue.json`. `push`: the write test (`[check] probe`) is allowed.
async fn catalogue_step(
    config: &Config,
    state: &Path,
    tor: Arc<dyn Connector>,
    push: bool,
) -> Result<catalogue::Figures> {
    let k = &config.catalogue;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let started = std::time::Instant::now();
    let budget = Duration::from_secs(k.limit_secs);
    let mut cat = catalogue::Catalogue::load(state)?;
    let geohash = union_urls(state)?;
    let known: std::collections::BTreeSet<String> =
        geohash.union(&recommended_urls(config)).cloned().collect();
    let found = catalogue::discover(
        &k.seeds,
        tor.clone(),
        (budget / 3).min(Duration::from_secs(300)),
    )
    .await;
    println!(
        "catalogue: {} of {} seed(s) answered: {} relays named by relay lists, {} by reports",
        found.seeds_answered,
        k.seeds.len(),
        found.named.len(),
        found.reported.len()
    );
    cat.add(&found, &known, &geohash, now);
    if let Some(h) = read_health(state)? {
        cat.copy_health(&h);
    }
    let batch = cat.plan(k.rotation_days, now);
    let left = budget.saturating_sub(started.elapsed());
    println!(
        "catalogue: testing {} of {} relays through Tor (1/{})",
        batch.len(),
        cat.relays.len(),
        k.rotation_days
    );
    if !batch.is_empty() && !left.is_zero() {
        let probe::Run {
            prober,
            complete,
            documents,
        } = probe::run(batch, tor.clone(), config.check.probe && push, left).await;
        if !complete {
            println!("catalogue: time limit reached: relays without an answer are marked unknown");
        }
        for (url, v) in &prober.qualification().verdicts {
            let nip11 = prober.nip11_of(url);
            // A relay that the time limit kept from a test has no verdict.
            if !catalogue::reached(complete, nip11.is_some(), v.probed) {
                continue;
            }
            let found = probe::found(v, nip11, documents.get(url).map(String::as_str));
            let length = nip11.and_then(|n| n.max_message_length);
            cat.record(url, verdict_state(v, nip11.is_some()), found, length, now);
        }
    }
    // The directory test writes on the relays of other people: only with `push`, and at
    // most `directory_test` relays.
    if push && k.directory_test > 0 {
        let store = retention::Store::load(state)?;
        let urls = candidates::to_test(&cat, &store, k.directory_test, k.rotation_days, now);
        let relays = candidates::Relays { tor: tor.clone() };
        for url in urls {
            if started.elapsed() >= budget {
                println!("catalogue: time limit reached: directory test stopped");
                break;
            }
            let outcome =
                candidates::directory_test(&relays, &url, now, candidates::READ_AFTER).await;
            println!("catalogue: directory test of {url}: {outcome:?}");
            // Unknown too: the relay is tested again at the next rotation, not each day.
            if let Some(e) = cat.relays.get_mut(&url) {
                e.directory = Some(candidates::DirectoryTest { outcome, at: now });
            }
        }
    }
    cat.prune(now);
    cat.save(state)?;
    let store = retention::Store::load(state)?;
    let mut figures = catalogue::Figures::of(&cat);
    if k.measure > 0 || k.directory_test > 0 {
        figures.candidates = candidates::USES
            .into_iter()
            .map(|u| (u, candidates::of(u, &cat, &store).0.len()))
            .collect();
    }
    println!(
        "catalogue: {} relays: usable {}, refused {}, no answer {}, not tested yet {}",
        cat.relays.len(),
        cat.count("usable"),
        cat.count("refused"),
        cat.count("unknown"),
        cat.count("untested")
    );
    Ok(figures)
}

/// The automatic step (`automatic.rs`): the settings with the lists of `[catalogue]
/// automatic` completed, or `None` when no list is automatic. It never fails: an error
/// leaves the lists of the settings. `push`: the choice is kept in `automatic.json`.
fn automatic_step(config: &Config, state: &Path, push: bool) -> Option<Config> {
    let k = &config.catalogue;
    let r = config.recommended.as_ref()?;
    if k.automatic.is_empty() {
        // The uses that left automatic start again from the settings when they come back.
        if push && state.join(automatic::FILE).exists() {
            if let Err(e) = automatic::Added::default().save(state) {
                eprintln!("automatic: {e:#}");
            }
        }
        return None;
    }
    let loaded = (|| -> Result<_> {
        Ok((
            automatic::Added::load(state)?,
            catalogue::Catalogue::load(state)?,
            retention::Store::load(state)?,
        ))
    })();
    let (before, cat, store) = match loaded {
        Ok(v) => v,
        Err(e) => {
            eprintln!("automatic: {e:#}; the lists of the settings are signed");
            return None;
        }
    };
    let mut completed = config.clone();
    let mut after = automatic::Added::default();
    for use_ in &k.automatic {
        let fixed = settings_list(r, use_).to_vec();
        let previous = before.lists.get(use_).cloned().unwrap_or_default();
        let (added, changes) =
            automatic::choose(use_, &fixed, &previous, k.automatic_size, &cat, &store);
        for c in changes {
            match c {
                automatic::Change::Added { url, why } => {
                    println!("automatic: {use_}: added {url} ({why})");
                }
                automatic::Change::Removed { url, why } => {
                    println!("automatic: {use_}: removed {url} ({why})");
                }
            }
        }
        if let Some(rc) = completed.recommended.as_mut() {
            settings_list_mut(rc, use_).extend(added.iter().cloned());
        }
        after.lists.insert(use_.clone(), added);
    }
    if push {
        if let Err(e) = after.save(state) {
            eprintln!("automatic: {e:#}");
        }
    }
    Some(completed)
}

/// The relays of `[recommended]` for a use of the catalogue.
fn settings_list<'a>(r: &'a config::Recommended, use_: &str) -> &'a [String] {
    match use_ {
        "b2-relays" => &r.b2_relays,
        "inbox-relays" => &r.inbox_relays,
        "directory-relays" => &r.directory_relays,
        _ => &r.server_relays,
    }
}

fn settings_list_mut<'a>(r: &'a mut config::Recommended, use_: &str) -> &'a mut Vec<String> {
    match use_ {
        "b2-relays" => &mut r.b2_relays,
        "inbox-relays" => &mut r.inbox_relays,
        "directory-relays" => &mut r.directory_relays,
        _ => &mut r.server_relays,
    }
}

/// The lines of `geo-lists candidates <use>`.
fn candidate_lines(state: &Path, use_: &str, why: bool) -> Result<Vec<String>> {
    let cat = catalogue::Catalogue::load(state)?;
    let store = retention::Store::load(state)?;
    let (kept, out) = candidates::of(use_, &cat, &store);
    let mut lines = vec![format!(
        "{use_}: {} candidate(s) among {} relays of the catalogue",
        kept.len(),
        cat.relays.len()
    )];
    for c in &kept {
        let keep = match (candidates::class_of(use_), c.keep) {
            (None, _) => String::new(),
            (Some(_), Some(s)) => format!("  keeps {s} s"),
            (Some(_), None) => "  retention not measured".into(),
        };
        let verified = if use_ == "directory-relays" && !c.verified {
            "  not verified"
        } else {
            ""
        };
        lines.push(format!(
            "{}  in {} relay list(s){keep}{verified}",
            c.url, c.lists
        ));
    }
    if why {
        lines.push(format!("left out: {}", out.len()));
        lines.extend(out.into_iter().map(|(url, r)| format!("{url}  {r}")));
    }
    Ok(lines)
}

/// The relays of the recommended lists, with the classes measured on each.
fn recommended_classes(
    config: &Config,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<retention::Class>> {
    use retention::Class;
    let mut out: std::collections::BTreeMap<_, std::collections::BTreeSet<Class>> =
        Default::default();
    let Some(r) = &config.recommended else {
        return out;
    };
    let lists: [(&[String], Class); 4] = [
        (&r.b2_relays, Class::Ephemeral),
        (&r.dm_relays, Class::GiftWrap),
        (&r.inbox_relays, Class::GiftWrap),
        (&r.server_relays, Class::Nip29),
    ];
    for (relays, class) in lists {
        for url in relays {
            if let Some(u) = geohash_relays::directory::normalize_url(url) {
                out.entry(u).or_default().insert(class);
            }
        }
    }
    out
}

/// The measure of the retention time (`retention.rs`), for the relays checked in this
/// run and the witnesses in progress; at most `RUN_LIMIT`.
async fn measure(
    config: &Config,
    settings: &Path,
    state: &Path,
    tor: Arc<dyn Connector>,
    checked: &std::collections::BTreeMap<String, u32>,
) -> Result<()> {
    let csv = read_opt(&state.join(lists::UNION))?.unwrap_or_default();
    let geohash: std::collections::BTreeSet<String> = RelayDirectory::parse(&csv, Platform::Ios)
        .relays()
        .iter()
        .filter_map(|r| geohash_relays::directory::normalize_url(&r.url))
        .collect();
    let mut recommended = recommended_classes(config);
    // The relays that the automatic choice added are relays of the signed lists too.
    if config.recommended.is_some() {
        for (use_, urls) in automatic::Added::load(state)?.lists {
            if !config.catalogue.automatic.contains(&use_) {
                continue;
            }
            if let Some(class) = candidates::class_of(&use_) {
                for u in urls {
                    recommended.entry(u).or_default().insert(class);
                }
            }
        }
    }
    let mut store = retention::Store::load(state)?;
    let now = geohash_relays_net::nostr::unix_now();
    let in_catalogue = if config.catalogue.enabled && config.catalogue.measure > 0 {
        let cat = catalogue::Catalogue::load(state)?;
        candidates::to_measure(&cat, &store, config.catalogue.measure)
    } else {
        Default::default()
    };
    let targets = retention::Plan {
        geohash: &geohash,
        checked,
        recommended: &recommended,
        catalogue: &in_catalogue,
        rotation_days: config.check.rotation_days,
    }
    .targets(&mut store, now);
    let writes = targets.iter().filter(|t| t.write).count();
    println!(
        "retention: {} relays, witnesses written on {writes}, up to {} min",
        targets.len(),
        retention::RUN_LIMIT / 60
    );
    let lists_key = if config.recommended.is_some() {
        recommended::secret(settings)?
    } else {
        None
    };
    let ctx = retention::Measure {
        lists_key,
        deadline: now + retention::RUN_LIMIT,
    };
    let store = retention::run(
        store,
        targets,
        Arc::new(retention::Relays { tor }),
        Arc::new(retention::SystemClock),
        Arc::new(ctx),
        |s| {
            if let Err(e) = s.save(state) {
                eprintln!("retention: {e:#}");
            }
        },
    )
    .await;
    store.save(state)?;
    Ok(())
}

/// Writes `retention.json` into `out`; returns its entry for the manifest, kept as it
/// was while the file does not change.
fn write_retention(
    state: &Path,
    out: &Path,
    previous: Option<&Manifest>,
    stamp: &str,
) -> Result<(ListEntry, bool)> {
    let store = retention::Store::load(state)?;
    let path = out.join(retention::FILE);
    let old = read_opt(&path)?;
    let text = retention::Report::of(&store, old.as_deref(), stamp).to_json();
    let wrote = write_if_changed(&path, &text)?;
    let sha256 = lists::sha256_hex(text.as_bytes());
    let changed_at = previous
        .and_then(|m| m.lists.iter().find(|l| l.platform == retention::PLATFORM))
        .filter(|l| l.sha256 == sha256)
        .map_or_else(|| stamp.to_owned(), |l| l.changed_at.clone());
    let relays = serde_json::from_str::<retention::Report>(&text).map_or(0, |r| r.relays.len());
    Ok((
        ListEntry {
            name: retention::NAME.into(),
            platform: retention::PLATFORM.into(),
            file: retention::FILE.into(),
            source: retention::SOURCE.into(),
            sha256,
            changed_at,
            relays,
            removed: 0,
            refused_upstream: None,
        },
        wrote,
    ))
}

/// Returns, per list: (name, relays published, relays left out).
fn publish(config: &Config, settings: &Path, state: &Path) -> Result<Vec<(String, usize, usize)>> {
    let out = &state.join(PUBLISHED);
    std::fs::create_dir_all(out).with_context(|| out.display().to_string())?;
    let previous = read_manifest(out)?;
    let remembered = read_state(state)?;
    let health = read_health(state)?;
    let refused = lists::refused(health.as_ref());
    let stamp = now();
    let mut entries = Vec::new();
    let mut counts = Vec::new();
    let mut changed = false;
    for s in &config.source {
        let platform = s.platform()?;
        let csv = read_opt(&state.join(UPSTREAM).join(s.file()))?
            .with_context(|| format!("{}: no list yet, run fetch first", s.name))?;
        let (kept, removed) = lists::filter(&csv, &refused);
        let dir = lists::check(&kept, platform)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("{}: list without the refused relays", s.name))?;
        let wrote = write_if_changed(&out.join(s.file()), &kept)?;
        changed |= wrote;
        let old = previous
            .as_ref()
            .and_then(|m| m.lists.iter().find(|l| l.name == s.name));
        let changed_at = match old {
            Some(e) if !wrote => e.changed_at.clone(),
            _ => stamp.clone(),
        };
        println!(
            "{}: {} relays published, {} left out (they refuse B2)",
            s.name,
            dir.len(),
            removed
        );
        counts.push((s.name.clone(), dir.len(), removed));
        entries.push(ListEntry {
            name: s.name.clone(),
            platform: platform.as_str().to_owned(),
            file: s.file(),
            source: s.url.clone(),
            sha256: lists::sha256_hex(kept.as_bytes()),
            changed_at,
            relays: dir.len(),
            removed,
            refused_upstream: remembered
                .iter()
                .find(|u| u.name == s.name)
                .and_then(|u| u.refused_upstream.clone()),
        });
    }
    // Written at each run; named by the manifest only with `[retention] publish`.
    let (entry, wrote) = write_retention(state, out, previous.as_ref(), &stamp)?;
    if config.retention.publish {
        changed |= wrote;
        entries.push(entry);
    }
    let union_len = read_opt(&state.join(lists::UNION))?
        .map(|c| RelayDirectory::parse(&c, Platform::Ios).len())
        .unwrap_or_default();
    let tested = health.as_ref().map_or(0, |h| h.relays.len());
    let manifest = Manifest {
        schema: lists::SCHEMA,
        generated_at: String::new(),
        lists: entries,
        check: Some(CheckEntry {
            through: "tor".into(),
            rotation_days: config.check.rotation_days,
            tested,
            refused: refused.len(),
            untested: union_len.saturating_sub(tested),
        }),
    }
    .stamp(previous.as_ref(), &stamp);
    let manifest_json = manifest.to_json();
    changed |= write_if_changed(&out.join(lists::MANIFEST), &manifest_json)?;
    changed |= sign(config, settings, state, &manifest_json)?;
    println!(
        "{}",
        if changed {
            "lists changed"
        } else {
            "lists unchanged"
        }
    );
    Ok(counts)
}

/// Signs the recommended lists and the manifest's description into `<state>/published-lists`
/// (`[recommended]`); returns whether a file changed. Without `[recommended]`, nothing.
fn sign(config: &Config, settings: &Path, state: &Path, manifest: &str) -> Result<bool> {
    let Some(r) = &config.recommended else {
        return Ok(false);
    };
    // Without a key, the geohash lists still go out: only the signed lists wait for
    // `geo-lists keygen`.
    let Some(key) = recommended::secret(settings)? else {
        eprintln!(
            "[recommended]: not signed, no key yet; run `geo-lists keygen` ({}= in {})",
            recommended::SECRET,
            config::token_path(settings).display()
        );
        return Ok(false);
    };
    let out = state.join(SIGNED);
    std::fs::create_dir_all(&out).with_context(|| out.display().to_string())?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let mut changed = false;
    // A list no longer published (left empty) leaves the folder: only the files of this
    // run stay.
    let keep = recommended::file_names(r);
    for entry in std::fs::read_dir(&out).with_context(|| out.display().to_string())? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !keep.iter().any(|k| k == name) {
            std::fs::remove_file(&path).with_context(|| path.display().to_string())?;
            changed = true;
        }
    }
    for (name, relays) in recommended::lists(r) {
        let file = out.join(format!("{name}.json"));
        let previous = read_opt(&file)?;
        let event = if name == recommended::BLOSSOM {
            recommended::blossom_list(&key, relays, previous.as_deref(), now)?
        } else if name == recommended::PROPOSED {
            recommended::proposed_list(&key, relays, previous.as_deref(), now)?
        } else {
            recommended::relay_set(&key, name, relays, previous.as_deref(), now)?
        };
        changed |= write_if_changed(&file, &event)?;
    }
    if !r.call_servers.is_empty() {
        let file = out.join(format!("{}.json", recommended::CALL));
        let previous = read_opt(&file)?;
        let event = recommended::call_list(&key, &r.call_servers, previous.as_deref(), now)?;
        changed |= write_if_changed(&file, &event)?;
    }
    let p = &config.publish;
    let url = format!(
        "https://raw.githubusercontent.com/{}/{}/{}/{}",
        p.repository,
        p.branch,
        p.directory,
        lists::MANIFEST
    );
    let file = out.join(recommended::GEOHASH_FILE);
    let previous = read_opt(&file)?;
    let event = recommended::manifest_file(
        &key,
        &url,
        &lists::sha256_hex(manifest.as_bytes()),
        previous.as_deref(),
        now,
    );
    changed |= write_if_changed(&file, &event)?;
    Ok(changed)
}

/// The signed files to send: (name, text).
fn signed_files(config: &Config, state: &Path) -> Result<Vec<(String, String)>> {
    let Some(r) = &config.recommended else {
        return Ok(Vec::new());
    };
    let out = state.join(SIGNED);
    let mut files = Vec::new();
    for name in recommended::file_names(r) {
        if let Some(t) = read_opt(&out.join(&name))? {
            files.push((name, t));
        }
    }
    Ok(files)
}

/// Sends the signed lists to the relays of `[recommended]`, through Tor.
async fn send_to_relays(
    config: &Config,
    settings: &Path,
    state: &Path,
    tor: Arc<dyn Connector>,
) -> Result<Option<(usize, usize)>> {
    let Some(r) = &config.recommended else {
        return Ok(None);
    };
    if r.relays.is_empty() {
        return Ok(None);
    }
    let Some(key) = recommended::secret(settings)? else {
        return Ok(None);
    };
    let events: Vec<String> = signed_files(config, state)?
        .into_iter()
        .filter(|(n, _)| n != recommended::GEOHASH_FILE)
        .map(|(_, t)| t)
        .collect();
    let n = recommended::send_to_relays(&r.relays, &events, &key, tor).await;
    println!("recommended lists: on {n} of {} relay(s)", r.relays.len());
    Ok(Some((n, r.relays.len())))
}

/// Sends the published files when the manifest differs from the last one sent (also
/// after a failed send).
async fn send(config: &Config, settings: &Path, state: &Path) -> Result<()> {
    let out = state.join(PUBLISHED);
    let manifest = read_opt(&out.join(lists::MANIFEST))?.context("nothing to send")?;
    let signed = signed_files(config, state)?;
    let mut all = manifest.clone();
    for (_, t) in &signed {
        all.push_str(t);
    }
    let digest = lists::sha256_hex(all.as_bytes());
    if read_opt(&state.join(SENT))?.as_deref().map(str::trim) == Some(digest.as_str()) {
        println!("already sent");
        return Ok(());
    }
    let token = config::token(settings)?.with_context(|| {
        format!(
            "no GitHub token: GH_TOKEN= is empty in {}",
            config::token_path(settings).display()
        )
    })?;
    let p = &config.publish;
    let mut files = Vec::new();
    for s in &config.source {
        let text = read_opt(&out.join(s.file()))?.with_context(|| s.file())?;
        files.push((format!("{}/{}", p.directory, s.file()), text));
    }
    if config.retention.publish {
        let text = read_opt(&out.join(retention::FILE))?.context(retention::FILE)?;
        files.push((format!("{}/{}", p.directory, retention::FILE), text));
    }
    files.push((format!("{}/{}", p.directory, lists::MANIFEST), manifest));
    if let Some(r) = &config.recommended {
        for (name, text) in signed {
            files.push((format!("{}/{name}", r.directory), text));
        }
    }
    let gh = github::GitHub::new(p, token)?;
    let day = &now()[..10];
    let id = gh
        .commit(
            &p.branch,
            &files,
            &format!("Geohash relay lists of {day}"),
            (&p.author_name, &p.author_email),
        )
        .await?;
    write_if_changed(&state.join(SENT), &format!("{digest}\n"))?;
    println!(
        "sent to {} ({}): {}",
        p.repository,
        p.branch,
        &id[..12.min(id.len())]
    );
    Ok(())
}

/// The conditions of a run, Tor excepted (see `checks.rs`).
async fn conditions(config: &Config, settings: &Path) -> Vec<checks::Check> {
    let mut all = checks::github(config, settings).await;
    all.push(checks::key(config, settings));
    all
}

/// One whole run. Its state goes to `<state>/geo-lists.prom`, also when it fails.
async fn run_once(config: &Config, settings: &Path, push: bool) -> Result<()> {
    let state = config.state_dir()?;
    std::fs::create_dir_all(&state).with_context(|| state.display().to_string())?;
    // One run at a time: the daily run and a run started by hand share the working files.
    let _mark = RunMark::take(&state)?;
    let mut report = state::State {
        last_success: state::State::previous_success(&state),
        ..state::State::default()
    };
    let result = run_steps(config, settings, push, &state, &mut report).await;
    report.last_run = time::OffsetDateTime::now_utc().unix_timestamp();
    if result.is_ok() && push {
        report.last_success = Some(report.last_run);
    }
    // Unreadable working files are a failure of the run: the supervision sees it.
    let result = match status::Summary::read(&state) {
        Ok(s) => {
            report.summary = Some(s);
            result
        }
        Err(e) => result.and(Err(e.context("state"))),
    };
    report.ok = result.is_ok();
    report.write(&state)?;
    // The outcome of the run, for `geo-lists status`.
    let outcome = match &result {
        Ok(()) => "ok\n".to_owned(),
        Err(e) => format!("failed: {e:#}\n"),
    };
    write_if_changed(&state.join(LAST_RUN), &outcome)?;
    result
}

async fn run_steps(
    config: &Config,
    settings: &Path,
    push: bool,
    state: &Path,
    report: &mut state::State,
) -> Result<()> {
    // The state file always says the truth about each check, so that the supervision sees
    // a missing token. A run that sends nothing does not need the token nor its rights.
    report.checks = conditions(config, settings).await;
    if let Some(why) = checks::failures(&checks::needed(&report.checks, push)) {
        bail!("run refused: {why}");
    }
    let tor = match tor(config, state).await {
        Ok(t) => {
            report.checks.push(checks::Check {
                name: "tor",
                failure: None,
            });
            t
        }
        Err(e) => {
            report.checks.push(checks::Check {
                name: "tor",
                failure: Some(format!("{e:#}")),
            });
            return Err(e.context("run refused: Tor does not connect"));
        }
    };
    let read = fetch(config, state, tor.as_ref()).await?;
    let tor_for_relays = tor.clone();
    let checked = check(config, state, tor.clone()).await?;
    // The catalogue writes only catalogue.json: its failure never stops the lists.
    if config.catalogue.enabled {
        match catalogue_step(config, state, tor.clone(), push).await {
            Ok(f) => report.catalogue = Some(f),
            Err(e) => eprintln!("catalogue: {e:#}"),
        }
    }
    // A test run (`--no-push`) writes nothing on the relays. A failed measure leaves the
    // witnesses of the previous runs as they were.
    if push {
        if let Err(e) = measure(config, settings, state, tor, &checked).await {
            eprintln!("retention: {e:#}");
        }
    }
    // `[catalogue] automatic`: the lists to sign, completed. Empty: the settings as they
    // are.
    let completed = automatic_step(config, state, push);
    let config = completed.as_ref().unwrap_or(config);
    let published = publish(config, settings, state)?;
    report.sources = read
        .into_iter()
        .map(|(name, n)| {
            let (p, r) = published
                .iter()
                .find(|(s, _, _)| *s == name)
                .map_or((0, 0), |(_, p, r)| (*p, *r));
            (name, n, p, r)
        })
        .collect();
    if push {
        send(config, settings, state).await?;
        report.relays_accepted =
            send_to_relays(config, settings, state, tor_for_relays.clone()).await?;
        // The last step. Its failure never stops the lists: it is reported in the
        // journal and in the metrics.
        if config.monitor.enabled {
            report.monitor = Some(monitor_step(config, settings, state, tor_for_relays).await);
        }
    }
    Ok(())
}

/// The monitor step: never an error. A failure (no key, a broken state file) is written
/// in the journal, and the metrics show no relay reached (E47).
async fn monitor_step(
    config: &Config,
    settings: &Path,
    state: &Path,
    tor: Arc<dyn Connector>,
) -> monitor::Report {
    match publish_verdicts(config, settings, state, tor).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("monitor: {e:#}");
            monitor::Report {
                relays: config.monitor.relays.len(),
                ..monitor::Report::default()
            }
        }
    }
}

/// The monitor step (`monitor.rs`): the verdicts of `health.json`, published on Nostr.
async fn publish_verdicts(
    config: &Config,
    settings: &Path,
    state: &Path,
    tor: Arc<dyn Connector>,
) -> Result<monitor::Report> {
    let key = monitor::secret(settings)?;
    let health = read_health(state)?;
    let days = config.check.rotation_days;
    let mut tested: Vec<monitor::Tested> = health
        .iter()
        .flat_map(|h| h.relays.iter())
        .filter_map(|h| monitor::Tested::of_health(h, days))
        .collect();
    // The catalogue's own verdicts (the geohash relays are already in health.json).
    let cat = if config.catalogue.enabled {
        Some(catalogue::Catalogue::load(state)?)
    } else {
        None
    };
    let cat_days = config.catalogue.rotation_days;
    tested.extend(
        cat.iter()
            .flat_map(|c| c.relays.iter())
            .filter(|(_, e)| !e.geohash)
            .filter_map(|(url, e)| monitor::Tested::of_entry(url, e, cat_days)),
    );
    let longest = if cat.is_some() {
        days.max(cat_days)
    } else {
        days
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let step = monitor::Step {
        settings: &config.monitor,
        key: &key,
        dir: state,
        frequency: i64::from(longest) * 86_400,
        probe: config.check.probe,
        now,
    };
    let report = monitor::run(&step, &tested, |url| {
        monitor::Live::connect(url, &key, tor.clone())
    })
    .await?;
    println!(
        "monitor: {} event(s) accepted, {} refused, {} waiting; {} of {} relay(s) reached",
        report.accepted, report.refused, report.waiting, report.reached, report.relays
    );
    Ok(report)
}

/// `geo-lists check`: every condition of a sending run, Tor included; prints one line
/// each. `Ok(false)` when one is missing.
async fn check_all(config: &Config, settings: &Path) -> Result<bool> {
    let mut all = conditions(config, settings).await;
    let state = config.state_dir()?;
    all.push(match tor(config, &state).await {
        Ok(_) => checks::Check {
            name: "tor",
            failure: None,
        },
        Err(e) => checks::Check {
            name: "tor",
            failure: Some(format!("{e:#}")),
        },
    });
    for c in &all {
        println!("{}", c.line());
    }
    // The monitor is not a condition of a run: its failure never stops the lists.
    if config.monitor.enabled {
        match monitor::secret(settings) {
            Ok(k) => println!(
                "monitor: key ok, public key {}",
                recommended::public_hex(&k)
            ),
            Err(e) => println!("monitor: {e:#} (the lists still go out)"),
        }
    }
    Ok(checks::failures(&all).is_none())
}

/// A Unix time as RFC 3339.
fn rfc3339(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .and_then(|d| d.format(&Rfc3339).ok())
        .unwrap_or_else(|| t.to_string())
}

/// The lines of `geo-lists status`.
fn status_lines(config: &Config) -> Result<Vec<String>> {
    let state = config.state_dir()?;
    let prom = read_opt(&state.join(state::FILE))?.unwrap_or_default();
    let value = |name: &str| {
        prom.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '))
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    let date = |t: Option<i64>| t.map(rfc3339).unwrap_or_else(|| "never".into());
    let outcome = read_opt(&state.join(LAST_RUN))?
        .map(|t| t.trim().to_owned())
        .unwrap_or_else(|| "unknown".into());
    let (hh, mm) = config.schedule.time()?;
    let next = time::OffsetDateTime::now_utc() + time::Duration::seconds(until(hh, mm) as i64);
    let failed: Vec<&str> = prom
        .lines()
        .filter_map(|l| l.strip_prefix("geo_lists_check_ok{check=\""))
        .filter_map(|l| l.strip_suffix("\"} 0"))
        .collect();
    let mut out = Vec::new();
    match running(&state) {
        Some((pid, start, true)) => out.push(format!(
            "run in progress since {} (process {pid})",
            rfc3339(start)
        )),
        Some((_, start, false)) => out.push(format!(
            "the run started at {} stopped before its end",
            rfc3339(start)
        )),
        None => {}
    }
    out.extend([
        format!(
            "last run: {} ({outcome})",
            date(value("geo_lists_last_run_timestamp_seconds"))
        ),
        format!(
            "last success: {}",
            date(value("geo_lists_last_success_timestamp_seconds"))
        ),
        format!(
            "next run: {}",
            date(Some((next.unix_timestamp() + 30) / 60 * 60))
        ),
        if prom.is_empty() {
            "checks: no run yet".to_owned()
        } else if failed.is_empty() {
            "checks: all ok at the last run".to_owned()
        } else {
            format!("checks failed at the last run: {}", failed.join(", "))
        },
    ]);
    out.extend(status::Summary::read(&state)?.lines());
    Ok(out)
}

/// Seconds until the next `hh:mm` UTC.
fn until(hh: u8, mm: u8) -> u64 {
    let now = time::OffsetDateTime::now_utc();
    let today = now.replace_time(time::Time::from_hms(hh, mm, 0).expect("checked in the settings"));
    let next = if today > now {
        today
    } else {
        today + time::Duration::days(1)
    };
    (next - now).whole_seconds().max(1) as u64
}

/// The service: a run every day; the settings are read again before each run.
async fn serve(path: &Path) -> Result<()> {
    loop {
        let (hh, mm) = Config::load(path)?.schedule.time()?;
        let wait = until(hh, mm);
        println!("next run at {hh:02}:{mm:02} UTC, in {} min", wait / 60);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
            _ = tokio::signal::ctrl_c() => return Ok(()),
        }
        match Config::load(path) {
            Ok(config) => {
                if let Err(e) = run_once(&config, path, true).await {
                    eprintln!("run failed: {e:#}");
                }
            }
            Err(e) => eprintln!("run skipped: {e:#}"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    let path = match cli.config {
        Some(p) => p,
        None => config::default_path()?,
    };
    match cli.command {
        Command::Serve => serve(&path).await,
        Command::Run { no_push } => run_once(&Config::load(&path)?, &path, !no_push).await,
        Command::Setup { files_only } => {
            setup::run(&path, files_only)?;
            if files_only {
                return Ok(());
            }
            // The service starts only when every condition holds.
            if check_all(&Config::load(&path)?, &path).await? {
                setup::start()
            } else {
                println!(
                    "the service is enabled but not started: complete what is missing, then \
                     geo-lists check, then systemctl --user restart geo-lists"
                );
                Ok(())
            }
        }
        Command::Check => {
            if check_all(&Config::load(&path)?, &path).await? {
                Ok(())
            } else {
                std::process::exit(1)
            }
        }
        Command::Keygen { monitor: true } => {
            let key = match monitor::secret(&path) {
                Ok(k) => {
                    println!("the key of the monitor already exists");
                    k
                }
                Err(_) if config::env_line(&path, monitor::SECRET)?.is_none() => {
                    let hex = recommended::new_secret_hex();
                    config::set_env_line(&path, monitor::SECRET, &hex)?;
                    println!(
                        "new key of the monitor, kept in {}",
                        config::token_path(&path).display()
                    );
                    monitor::secret(&path)?
                }
                Err(e) => return Err(e),
            };
            println!(
                "public key of the monitor (hex): {}",
                recommended::public_hex(&key)
            );
            Ok(())
        }
        Command::Keygen { monitor: false } => {
            let key = match recommended::secret(&path)? {
                Some(k) => {
                    println!("the key of the recommended lists already exists");
                    k
                }
                None => {
                    let hex = recommended::new_secret_hex();
                    config::set_env_line(&path, recommended::SECRET, &hex)?;
                    println!(
                        "new key of the recommended lists, kept in {}",
                        config::token_path(&path).display()
                    );
                    recommended::key_from_hex(&hex)?
                }
            };
            let public = recommended::public_hex(&key);
            println!("public key (B2_LISTS_KEY of the nodes): {public}");
            if config::set_public_key(&path, &public)? {
                println!("written in {}: public_key = \"{public}\"", path.display());
            } else {
                println!(
                    "[recommended] public_key of {} is kept; `geo-lists check` compares it \
                     with this key",
                    path.display()
                );
            }
            Ok(())
        }
        Command::Candidates { r#use, why } => {
            let state = Config::load(&path)?.state_dir()?;
            for line in candidate_lines(&state, &r#use, why)? {
                println!("{line}");
            }
            Ok(())
        }
        Command::Status => {
            for line in status_lines(&Config::load(&path)?)? {
                println!("{line}");
            }
            Ok(())
        }
        Command::Settings => {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("settings file {}", path.display()))?;
            let c = Config::load(&path)?;
            println!("settings: {} (valid)", path.display());
            println!("working files: {}", c.state_dir()?.display());
            for (name, value, from) in c.origins(&text) {
                println!("{name} = {value} ({from})");
            }
            println!(
                "GitHub token: {}",
                if config::token(&path)?.is_some() {
                    "set".to_owned()
                } else {
                    format!(
                        "missing (GH_TOKEN= in {})",
                        config::token_path(&path).display()
                    )
                }
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geohash_relays_net::nostr::Event;

    /// The call servers of the tests.
    const CALL_SERVERS: &str =
        r#"call_servers = [["https://call.example.org:4443", "https://relay.example.org/auth"]]"#;

    /// An account with the template settings, its `public_key` replaced by the key of a
    /// new secret, kept in the token file. The example of the call servers is used.
    fn account() -> (tempfile::TempDir, PathBuf, String) {
        let d = tempfile::tempdir().unwrap();
        let settings = d.path().join("geo-lists.toml");
        let secret = recommended::new_secret_hex();
        let public = recommended::public_hex(&recommended::key_from_hex(&secret).unwrap());
        let text: String = config::EXAMPLE
            .lines()
            .filter(|l| !l.starts_with("public_key = "))
            .map(|l| match l {
                "#call_servers = []" => CALL_SERVERS.to_owned(),
                _ => l.to_owned(),
            })
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(&settings, text).unwrap();
        assert!(config::set_public_key(&settings, &public).unwrap());
        std::fs::write(
            config::token_path(&settings),
            format!("GH_TOKEN=x\n{}={secret}\n", recommended::SECRET),
        )
        .unwrap();
        (d, settings, public)
    }

    /// E8, E11: every signed file is valid, signed by the key the nodes know, and
    /// `geohash.json` gives the SHA-256 of the manifest written. With
    /// `GEO_LISTS_WRITE_FIXTURES=1`, the files are also copied to `tests/signed/`: the tests
    /// of `b2-lists` read them with the nodes' own checks.
    #[test]
    fn the_nodes_can_read_what_is_signed() {
        let (d, settings, public) = account();
        let config = Config::load(&settings).unwrap();
        let state = d.path().join("state");
        let manifest = "{\"lists\":[]}\n";
        assert!(sign(&config, &settings, &state, manifest).unwrap());
        let out = state.join(SIGNED);
        let mut names: Vec<String> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "b2-relays.json",
                "blossom-servers.json",
                "call-servers.json",
                "dm-relays.json",
                "geohash.json",
                "inbox-relays.json",
                "server-relays.json"
            ]
        );
        for name in &names {
            let e: Event =
                serde_json::from_str(&std::fs::read_to_string(out.join(name)).unwrap()).unwrap();
            assert!(e.verify().is_ok(), "{name}");
            assert_eq!(e.pubkey, public, "{name}");
        }
        let g: Event =
            serde_json::from_str(&std::fs::read_to_string(out.join("geohash.json")).unwrap())
                .unwrap();
        assert_eq!(
            g.tag_value("x"),
            Some(lists::sha256_hex(manifest.as_bytes()).as_str())
        );
        if std::env::var_os("GEO_LISTS_WRITE_FIXTURES").is_some() {
            let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/signed");
            std::fs::create_dir_all(&fixtures).unwrap();
            for name in &names {
                std::fs::copy(out.join(name), fixtures.join(name)).unwrap();
            }
            std::fs::write(fixtures.join("public_key"), format!("{public}\n")).unwrap();
            std::fs::write(fixtures.join("manifest.json"), manifest).unwrap();
        }
    }

    /// The signed files of `tests/signed/` are still what this version writes: same kinds
    /// and tags, valid signatures.
    #[test]
    fn the_fixtures_match_this_version() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/signed");
        let public = std::fs::read_to_string(fixtures.join("public_key")).unwrap();
        let manifest = std::fs::read_to_string(fixtures.join("manifest.json")).unwrap();
        let (d, settings, _) = account();
        let config = Config::load(&settings).unwrap();
        let state = d.path().join("state");
        sign(&config, &settings, &state, &manifest).unwrap();
        for entry in std::fs::read_dir(state.join(SIGNED)).unwrap() {
            let name = entry.unwrap().file_name();
            let read = |dir: &Path| -> Event {
                serde_json::from_str(&std::fs::read_to_string(dir.join(&name)).unwrap()).unwrap()
            };
            let (fixture, now) = (read(&fixtures), read(&state.join(SIGNED)));
            assert!(fixture.verify().is_ok(), "{name:?}");
            assert_eq!(fixture.pubkey, public.trim(), "{name:?}");
            assert_eq!(
                (fixture.kind, &fixture.tags, &fixture.content),
                (now.kind, &now.tags, &now.content),
                "{name:?}: run the tests with GEO_LISTS_WRITE_FIXTURES=1"
            );
        }
    }

    /// E58: `geo-lists candidates` lists the candidates, then with `--why` the relays left
    /// out and their reason.
    #[test]
    fn candidates_command() {
        let d = tempfile::tempdir().unwrap();
        let mut cat = catalogue::Catalogue::default();
        let free = probe::Requirements {
            auth: false,
            payment: false,
            writes: false,
            pow: Some(false),
        };
        cat.relays.insert(
            "wss://good.example".into(),
            catalogue::Entry {
                state: "usable".into(),
                requirements: Some(free.clone()),
                nips: Some(vec![1, 42]),
                lists: 4,
                ..catalogue::Entry::default()
            },
        );
        cat.relays.insert(
            "wss://paid.example".into(),
            catalogue::Entry {
                state: "refused".into(),
                requirements: Some(probe::Requirements {
                    payment: true,
                    ..free
                }),
                nips: Some(vec![42]),
                ..catalogue::Entry::default()
            },
        );
        cat.save(d.path()).unwrap();
        let lines = candidate_lines(d.path(), "inbox-relays", false).unwrap();
        assert_eq!(
            lines,
            [
                "inbox-relays: 1 candidate(s) among 2 relays of the catalogue",
                "wss://good.example  in 4 relay list(s)  retention not measured",
            ]
        );
        let lines = candidate_lines(d.path(), "directory-relays", true).unwrap();
        assert_eq!(
            lines[1],
            "wss://good.example  in 4 relay list(s)  not verified"
        );
        assert_eq!(lines[2], "left out: 1");
        assert_eq!(lines[3], "wss://paid.example  payment required");
    }

    /// E51: the catalogue never changes the geohash lists nor the signed lists: the same
    /// inputs, with and without a full catalogue, give the same bytes.
    #[test]
    fn the_catalogue_never_changes_the_lists() {
        let (d, settings, _) = account();
        let state = d.path().join("state");
        let upstream = state.join(UPSTREAM);
        std::fs::create_dir_all(&upstream).unwrap();
        let built_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        for f in ["ios.csv", "android.csv"] {
            std::fs::copy(built_in.join(f), upstream.join(f)).unwrap();
        }
        let config = Config::load(&settings).unwrap();
        publish(&config, &settings, &state).unwrap();
        let files = |dir: &Path| -> Vec<(String, String)> {
            let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .map(|p| {
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    (name, std::fs::read_to_string(&p).unwrap())
                })
                .collect();
            out.sort();
            out
        };
        let before = (files(&state.join(PUBLISHED)), files(&state.join(SIGNED)));
        let mut cat = catalogue::Catalogue::default();
        let found = catalogue::Discovered {
            named: (0..100)
                .map(|i| (format!("wss://c{i}.example"), 5))
                .collect(),
            ..Default::default()
        };
        cat.add(&found, &Default::default(), &Default::default(), 1);
        for url in cat.relays.keys().cloned().collect::<Vec<_>>() {
            cat.record(&url, "usable", probe::Found::default(), Some(1 << 20), 1);
        }
        cat.save(&state).unwrap();
        publish(&config, &settings, &state).unwrap();
        let after = (files(&state.join(PUBLISHED)), files(&state.join(SIGNED)));
        assert_eq!(before, after);
        assert!(before.0.iter().any(|(n, _)| n == "ios.csv"));
        assert!(before.1.iter().any(|(n, _)| n == "dm-relays.json"));
    }

    /// E63, E64: with `automatic = []`, a catalogue full of good candidates changes no
    /// signed list; with `automatic = ["inbox-relays"]`, one relay is added after the
    /// relays of the settings, and only that list changes.
    #[test]
    fn automatic_lists() {
        let (d, settings, _) = account();
        let state = d.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let mut config = Config::load(&settings).unwrap();
        config.catalogue.enabled = true;
        config.catalogue.measure = 5;
        let mut cat = catalogue::Catalogue::default();
        let mut store = retention::Store::default();
        for i in 0..10 {
            let url = format!("wss://c{i}.example");
            cat.relays.insert(
                url.clone(),
                catalogue::Entry {
                    state: "usable".into(),
                    requirements: Some(probe::Requirements {
                        auth: false,
                        payment: false,
                        writes: false,
                        pow: Some(false),
                    }),
                    nips: Some(vec![1, 29, 42]),
                    max_message_length: Some(1 << 20),
                    lists: 10 - i,
                    ..catalogue::Entry::default()
                },
            );
            let mut s = retention::RelayState::default();
            for class in [
                retention::Class::Ephemeral,
                retention::Class::GiftWrap,
                retention::Class::Nip29,
            ] {
                let mut w = retention::Witness::refused(class, 0);
                w.refused = false;
                w.value = Some(86_400);
                s.witnesses.push(w);
            }
            store.relays.insert(url, s);
        }
        cat.save(&state).unwrap();
        store.save(&state).unwrap();
        assert!(automatic_step(&config, &state, true).is_none());
        assert!(!state.join(automatic::FILE).exists());
        config.catalogue.automatic = vec!["inbox-relays".into()];
        let fixed = config.recommended.as_ref().unwrap().inbox_relays.clone();
        let completed = automatic_step(&config, &state, true).unwrap();
        let r = completed.recommended.as_ref().unwrap();
        assert_eq!(r.inbox_relays[..fixed.len()], fixed[..]);
        assert_eq!(r.inbox_relays.len(), fixed.len() + 1);
        assert_eq!(r.inbox_relays.last().unwrap(), "wss://c0.example");
        let base = config.recommended.as_ref().unwrap();
        assert_eq!(r.b2_relays, base.b2_relays);
        assert_eq!(r.dm_relays, base.dm_relays);
        assert_eq!(r.server_relays, base.server_relays);
        assert_eq!(r.directory_relays, base.directory_relays);
        // Kept for the next run; when the use leaves automatic, back to the settings.
        let kept = automatic::Added::load(&state).unwrap();
        assert_eq!(kept.lists["inbox-relays"], ["wss://c0.example"]);
        config.catalogue.automatic.clear();
        assert!(automatic_step(&config, &state, true).is_none());
        assert!(automatic::Added::load(&state).unwrap().lists.is_empty());
        // The use comes back: one relay added again, not all the old ones.
        config.catalogue.automatic = vec!["inbox-relays".into()];
        automatic_step(&config, &state, true).unwrap();
        automatic_step(&config, &state, true).unwrap();
        config.catalogue.automatic.clear();
        automatic_step(&config, &state, true);
        config.catalogue.automatic = vec!["inbox-relays".into()];
        let back = automatic_step(&config, &state, true).unwrap();
        let r = back.recommended.as_ref().unwrap();
        assert_eq!(r.inbox_relays.len(), fixed.len() + 1);
    }

    /// E52: seeds down: the catalogue step ends within its time limit, without an error,
    /// and changes nothing but `catalogue.json`.
    #[tokio::test]
    async fn seeds_down_never_stop_the_lists() {
        let (d, settings, _) = account();
        let mut config = Config::load(&settings).unwrap();
        config.catalogue.enabled = true;
        config.catalogue.limit_secs = 6;
        let state = d.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let tor: Arc<dyn Connector> = Arc::new(Socks5::new("[::1]:9".parse().unwrap()));
        let started = std::time::Instant::now();
        let f = catalogue_step(&config, &state, tor, true).await.unwrap();
        assert!(started.elapsed() < Duration::from_secs(30));
        let names: Vec<_> = std::fs::read_dir(&state)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [catalogue::FILE]);
        // The relays of [recommended] are in the catalogue; no answer, so none usable.
        assert!(f.relays.contains(&("usable", 0)));
    }

    /// E47, E48: without the monitor key, the monitor step fails and says so, and the run
    /// goes on; the key of the lists is refused as monitor key; the secret is never
    /// printed by `keygen --monitor`.
    #[tokio::test]
    async fn a_monitor_failure_never_stops_the_lists() {
        let (d, settings, _) = account();
        let mut config = Config::load(&settings).unwrap();
        config.monitor.enabled = true;
        config.monitor.relays = vec!["wss://dest.example".into()];
        let state = d.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let tor: Arc<dyn Connector> = Arc::new(Socks5::new("[::1]:9".parse().unwrap()));
        let r = monitor_step(&config, &settings, &state, tor).await;
        assert_eq!((r.relays, r.reached, r.accepted), (1, 0, 0));
        let lists = config::env_line(&settings, recommended::SECRET)
            .unwrap()
            .unwrap();
        config::set_env_line(&settings, monitor::SECRET, &lists).unwrap();
        let e = match monitor::secret(&settings) {
            Ok(_) => panic!("the key of the lists is accepted"),
            Err(e) => e.to_string(),
        };
        assert!(e.contains("key of the lists"), "{e}");
        assert!(!e.contains(&lists));
    }

    /// E12: the network library is built with Tor mandatory. Its features `bitchat`,
    /// `bitchat-android`, `client` and `census` bring direct connections: none is allowed.
    #[test]
    fn no_direct_connection_is_built() {
        let manifest: toml::Table = toml::from_str(include_str!("../Cargo.toml")).unwrap();
        let net = &manifest["dependencies"]["geohash-relays-net"];
        assert_eq!(net["default-features"].as_bool(), Some(false));
        let mut features: Vec<&str> = net["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .collect();
        features.sort();
        assert_eq!(features, ["arti", "console"]);
        // Only geo-lists uses the library: no other crate can add a feature.
        let lock = include_str!("../Cargo.lock");
        let users = lock
            .split("[[package]]")
            .filter(|p| p.contains("\n \"geohash-relays-net\""))
            .count();
        assert_eq!(users, 1, "only geo-lists depends on geohash-relays-net");
    }

    /// E33: `retention.json` is written at each run; the manifest names it, with every
    /// field of a list entry, only with `[retention] publish = true`, and reads it back.
    #[test]
    fn the_manifest_names_retention_only_when_asked() {
        let (d, settings, _) = account();
        let state = d.path().join("state");
        let upstream = state.join(UPSTREAM);
        std::fs::create_dir_all(&upstream).unwrap();
        let built_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        for f in ["ios.csv", "android.csv"] {
            std::fs::copy(built_in.join(f), upstream.join(f)).unwrap();
        }
        let config = Config::load(&settings).unwrap();
        assert!(!config.retention.publish);
        publish(&config, &settings, &state).unwrap();
        let out = state.join(PUBLISHED);
        assert!(out.join(retention::FILE).exists());
        let m = read_manifest(&out).unwrap().unwrap();
        assert!(m.lists.iter().all(|l| l.platform != retention::PLATFORM));
        let text = std::fs::read_to_string(&settings)
            .unwrap()
            .replace("#publish = false", "publish = true");
        std::fs::write(&settings, text).unwrap();
        let config = Config::load(&settings).unwrap();
        assert!(config.retention.publish);
        publish(&config, &settings, &state).unwrap();
        let m = read_manifest(&out).unwrap().unwrap();
        let e = m
            .lists
            .iter()
            .find(|l| l.platform == retention::PLATFORM)
            .unwrap();
        let file = std::fs::read_to_string(out.join(retention::FILE)).unwrap();
        assert_eq!(
            (
                e.name.as_str(),
                e.file.as_str(),
                e.source.as_str(),
                e.removed
            ),
            ("retention", "retention.json", "geo-lists", 0)
        );
        assert_eq!(e.sha256, lists::sha256_hex(file.as_bytes()));
        let json: serde_json::Value = serde_json::from_str(&m.to_json()).unwrap();
        let entry = json["lists"].as_array().unwrap().last().unwrap();
        for field in [
            "name",
            "platform",
            "file",
            "source",
            "sha256",
            "changed_at",
            "relays",
            "removed",
        ] {
            assert!(entry.get(field).is_some(), "{field}");
        }
        // A second run without change writes the same manifest.
        let before = std::fs::read_to_string(out.join(lists::MANIFEST)).unwrap();
        publish(&config, &settings, &state).unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join(lists::MANIFEST)).unwrap(),
            before
        );
    }

    /// D bis: a list left empty leaves the folder, and a second run with the same lists
    /// writes nothing more.
    #[test]
    fn the_signed_files_do_not_grow() {
        let (d, settings, _) = account();
        let state = d.path().join("state");
        let config = Config::load(&settings).unwrap();
        assert!(sign(&config, &settings, &state, "{}").unwrap());
        assert!(
            !sign(&config, &settings, &state, "{}").unwrap(),
            "nothing changed"
        );
        let text = std::fs::read_to_string(&settings)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with("dm_relays = "))
            .map(|l| format!("{l}\n"))
            .collect::<String>();
        std::fs::write(&settings, text).unwrap();
        let config = Config::load(&settings).unwrap();
        assert!(sign(&config, &settings, &state, "{}").unwrap());
        assert!(!state.join(SIGNED).join("dm-relays.json").exists());
        assert_eq!(std::fs::read_dir(state.join(SIGNED)).unwrap().count(), 6);
    }
}
