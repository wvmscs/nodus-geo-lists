// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! `geo-lists`: prepares the geohash relay lists that B2 nodes read from
//! wvmscs/nodusretis-org. Runs on the lab, through Tor, from the settings file.
//!
//! - `fetch`: downloads each app's list, keeps it byte for byte when the app would take
//!   it (else keeps the previous one, as the app does), writes the union and the manifest.
//! - `check`: checks a part of the union (1/`rotation_days`, new or moved relays first,
//!   then the oldest checks) with A6 of geohash-relays: NIP-11 document, and a test event
//!   when the settings ask for it. Updates `health.json`, which keeps every verdict.
//! - `get`: prints one setting, for the scripts of `scripts/geo-lists/`.
//!
//! Nothing is published here: `scripts/geo-lists/run.sh` proposes the files as a pull
//! request that the owner merges.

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
use lists::{Health, HealthEntry, ListEntry, Manifest, RelayHealth, UnionEntry};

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
    /// Download the lists, write them with the union and the manifest into DIR.
    Fetch {
        /// The `geohash` directory of a checkout of the publication repository.
        #[arg(long)]
        out: PathBuf,
    },
    /// Check the relays of DIR's union, write DIR/health.json and update the manifest.
    Check {
        #[arg(long)]
        out: PathBuf,
    },
    /// Print one setting (publish.repository, schedule.fetch…).
    Get { key: String },
}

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

async fn tor(config: &Config) -> Result<Arc<Socks5>> {
    let socks = Socks5::new(config.network.tor_socks);
    socks.check().await?;
    Ok(Arc::new(socks))
}

async fn fetch(config: &Config, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| out.display().to_string())?;
    let previous = read_manifest(out)?;
    let socks = tor(config).await?;
    let stamp = now();
    // Every list first: a network failure stops the run before anything is written.
    let mut downloaded = Vec::new();
    for s in &config.source {
        let csv = geohash_relays_net::lists::fetch(&s.url, socks.as_ref() as &dyn Connector)
            .await
            .with_context(|| format!("{}: {}", s.name, s.url))?;
        downloaded.push(csv);
    }
    let mut entries = Vec::new();
    let mut dirs: Vec<(String, RelayDirectory)> = Vec::new();
    for (s, fresh) in config.source.iter().zip(downloaded) {
        let platform: Platform = s.platform()?;
        let path = out.join(s.file());
        let old_entry = previous
            .as_ref()
            .and_then(|m| m.lists.iter().find(|l| l.name == s.name));
        let (csv, refused) = match lists::check(&fresh, platform) {
            Ok(_) => (fresh, None),
            Err(why) => {
                println!(
                    "{}: the newest list is refused ({why}), the previous one is kept",
                    s.name
                );
                let old = read_opt(&path)?
                    .with_context(|| format!("{}: refused ({why}) and no previous copy", s.name))?;
                (old, Some(why))
            }
        };
        let dir = lists::check(&csv, platform)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("{}: previous copy", s.name))?;
        let wrote = write_if_changed(&path, &csv)?;
        let changed_at = match old_entry {
            Some(e) if !wrote && e.source == s.url => e.changed_at.clone(),
            _ => stamp.clone(),
        };
        let mut entry = ListEntry::of(&s.name, platform, &s.url, &csv, &dir, &changed_at);
        entry.refused_upstream = refused;
        println!(
            "{}: {} relays, {} unreadable, {} duplicates, {}",
            s.name,
            entry.entries,
            entry.rejected,
            entry.duplicates,
            if wrote { "changed" } else { "unchanged" }
        );
        entries.push(entry);
        dirs.push((s.name.clone(), dir));
    }
    let named: Vec<(&str, &RelayDirectory)> = dirs.iter().map(|(n, d)| (n.as_str(), d)).collect();
    let union = lists::union(&named);
    let union_csv = lists::union_csv(&union);
    write_if_changed(&out.join(lists::UNION), &union_csv)?;
    println!("union: {} servers", union.len());
    let manifest = Manifest {
        schema: lists::SCHEMA,
        generated_at: String::new(),
        lists: entries,
        union: Some(UnionEntry {
            file: lists::UNION.into(),
            sha256: lists::sha256_hex(union_csv.as_bytes()),
            servers: union.len(),
        }),
        health: previous.as_ref().and_then(|m| m.health.clone()),
    }
    .stamp(previous.as_ref(), &stamp);
    let wrote = write_if_changed(&out.join(lists::MANIFEST), &manifest.to_json())?;
    println!("{}", if wrote { "changed" } else { "unchanged" });
    Ok(())
}

async fn check(config: &Config, out: &Path) -> Result<()> {
    let Some(previous) = read_manifest(out)? else {
        bail!("no manifest.json in {}: run fetch first", out.display());
    };
    let csv = read_opt(&out.join(lists::UNION))?.context("no union.csv: run fetch first")?;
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
    let old: Option<Health> = match read_opt(&out.join(lists::HEALTH))? {
        Some(text) => Some(serde_json::from_str(&text).context("health.json")?),
        None => None,
    };
    let days = config.check.rotation_days;
    let batch = lists::plan(&union, old.as_ref(), days);
    let socks = tor(config).await?;
    println!(
        "checking {} of {} relays through Tor (1/{days} of the union){}",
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
    let json = report.to_json();
    write_if_changed(&out.join(lists::HEALTH), &json)?;
    let (usable, refused, unknown) = (
        report.count("usable"),
        report.count("refused"),
        report.count("unknown"),
    );
    let unchecked = union.len() - report.relays.len();
    println!(
        "usable {usable}, refused {refused}, no answer {unknown}, not checked yet {unchecked}"
    );
    let manifest = Manifest {
        health: Some(HealthEntry {
            file: lists::HEALTH.into(),
            sha256: lists::sha256_hex(json.as_bytes()),
            checked_at: checked_at.clone(),
            usable,
            refused,
            unknown,
            unchecked,
        }),
        ..previous.clone()
    }
    .stamp(Some(&previous), &checked_at);
    write_if_changed(&out.join(lists::MANIFEST), &manifest.to_json())?;
    Ok(())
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
    match cli.command {
        Command::Fetch { out } => fetch(&config, &out).await,
        Command::Check { out } => check(&config, &out).await,
        Command::Get { key } => {
            println!("{}", config.get(&key)?);
            Ok(())
        }
    }
}
