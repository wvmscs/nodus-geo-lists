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

mod checks;
mod config;
mod github;
mod lists;
mod recommended;
mod setup;
mod state;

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
    /// Check the conditions of a run (token and its rights, clock, key of the lists, Tor)
    /// without running; exit 1 when one is missing.
    Check,
    /// Create the key of the recommended lists (B2_LISTS_SECRET= in the token file) when
    /// there is none, and print its public key: B2_LISTS_KEY of the nodes.
    Keygen,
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

async fn check(config: &Config, state: &Path, tor: Arc<dyn Connector>) -> Result<()> {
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
    let (prober, complete) = geohash_relays_net::qualify::run(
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
            let state = if !v.usable() {
                "refused"
            } else if v.probed || prober.nip11_of(url).is_some() {
                "usable"
            } else {
                "unknown"
            };
            let describe = |f: &geohash_relays::a6::Finding| format!("{} {f:?}", f.requirement());
            let (lat, lon) = place.get(url.as_str()).copied().unwrap_or_default();
            RelayHealth {
                url: url.clone(),
                lat,
                lon,
                checked_at: checked_at.clone(),
                probe: config.check.probe,
                state: state.into(),
                refusals: v.refusals.iter().map(describe).collect(),
                warnings: v.warnings.iter().map(describe).collect(),
            }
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
    Ok(())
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
    let keep: Vec<String> = recommended::lists(r)
        .iter()
        .map(|(n, _)| format!("{n}.json"))
        .chain([recommended::GEOHASH_FILE.to_owned()])
        .collect();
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
    for name in recommended::lists(r)
        .into_iter()
        .map(|(n, _)| format!("{n}.json"))
        .chain([recommended::GEOHASH_FILE.to_owned()])
    {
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
    let mut report = state::State {
        last_success: state::State::previous_success(&state),
        ..state::State::default()
    };
    let result = run_steps(config, settings, push, &state, &mut report).await;
    report.last_run = time::OffsetDateTime::now_utc().unix_timestamp();
    if result.is_ok() && push {
        report.last_success = Some(report.last_run);
    }
    report.write(&state)?;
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
    check(config, state, tor).await?;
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
        report.relays_accepted = send_to_relays(config, settings, state, tor_for_relays).await?;
    }
    Ok(())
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
    Ok(checks::failures(&all).is_none())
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
        Command::Keygen => {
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

    /// An account with the template settings, its `public_key` replaced by the key of a
    /// new secret, kept in the token file.
    fn account() -> (tempfile::TempDir, PathBuf, String) {
        let d = tempfile::tempdir().unwrap();
        let settings = d.path().join("geo-lists.toml");
        let secret = recommended::new_secret_hex();
        let public = recommended::public_hex(&recommended::key_from_hex(&secret).unwrap());
        let text: String = config::EXAMPLE
            .lines()
            .filter(|l| !l.starts_with("public_key = "))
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
        assert_eq!(std::fs::read_dir(state.join(SIGNED)).unwrap().count(), 5);
    }
}
