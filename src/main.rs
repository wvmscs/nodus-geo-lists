// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! `geo-lists`: prepares the geohash relay lists that B2 nodes read from
//! wvmscs/nodusretis-org. Runs on a server dedicated to it, through Tor, from the settings file.
//!
//! - `fetch`: downloads each app's list into the state directory, when the app would
//!   take it (else the previous one stays, as the app keeps it), and the union of them.
//! - `check`: tests a part of the union (1/`rotation_days`, new or moved relays first,
//!   then those tested longest ago) with A6 of geohash-relays; `health.json` of the state
//!   directory keeps every relay's last verdict.
//! - `publish`: writes into the publication directory each app's list without the
//!   relays that refuse B2, and `manifest.json`.
//! - `run`: the three, in order. `get`: prints one setting, for the scripts.
//!
//! The upload itself is done by `scripts/geo-lists/run.sh`.

mod config;
mod lists;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use geohash_relays::directory::{Platform, RelayDirectory};
use geohash_relays_net::connector::{Connector, Socks5};
use time::format_description::well_known::Rfc3339;

use config::Config;
use lists::{CheckEntry, Health, ListEntry, Manifest, RelayHealth};

#[derive(Parser)]
#[command(version, about = "Geohash relay lists for wvmscs/nodusretis-org")]
struct Cli {
    /// Settings file (default: ~/.config/b2/geo-lists.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download the apps' lists into the state directory.
    Fetch,
    /// Test a part of the relays, keep the verdicts in the state directory.
    Check,
    /// Write the lists without the refused relays, and the manifest, into DIR.
    Publish {
        /// The `geohash` directory of a checkout of the publication repository.
        #[arg(long)]
        out: PathBuf,
    },
    /// Fetch, check and publish.
    Run {
        #[arg(long)]
        out: PathBuf,
    },
    /// Print one setting (publish.repository, schedule.run…).
    Get { key: String },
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

async fn tor(config: &Config) -> Result<Arc<Socks5>> {
    let socks = Socks5::new(config.network.tor_socks);
    socks.check().await?;
    Ok(Arc::new(socks))
}

async fn fetch(config: &Config, state: &Path) -> Result<()> {
    let upstream_dir = state.join(UPSTREAM);
    std::fs::create_dir_all(&upstream_dir).with_context(|| upstream_dir.display().to_string())?;
    let socks = tor(config).await?;
    // Every list first: a network failure stops the run before anything is written.
    let mut downloaded = Vec::new();
    for s in &config.source {
        let csv = geohash_relays_net::lists::fetch(&s.url, socks.as_ref() as &dyn Connector)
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
    Ok(())
}

async fn check(config: &Config, state: &Path) -> Result<()> {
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
    let socks = tor(config).await?;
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
        socks,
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

fn publish(config: &Config, state: &Path, out: &Path) -> Result<bool> {
    std::fs::create_dir_all(out).with_context(|| out.display().to_string())?;
    let previous = read_manifest(out)?;
    let remembered = read_state(state)?;
    let health = read_health(state)?;
    let refused = lists::refused(health.as_ref());
    let stamp = now();
    let mut entries = Vec::new();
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
    changed |= write_if_changed(&out.join(lists::MANIFEST), &manifest.to_json())?;
    println!("{}", if changed { "changed" } else { "unchanged" });
    Ok(changed)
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
    let config = Config::load(&path)?;
    let state = config.state_dir()?;
    match cli.command {
        Command::Fetch => fetch(&config, &state).await,
        Command::Check => check(&config, &state).await,
        Command::Publish { out } => publish(&config, &state, &out).map(|_| ()),
        Command::Run { out } => {
            fetch(&config, &state).await?;
            check(&config, &state).await?;
            publish(&config, &state, &out).map(|_| ())
        }
        Command::Get { key } => {
            println!("{}", config.get(&key)?);
            Ok(())
        }
    }
}
