// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! What is published, built from the lists without any I/O: the check of a list as its
//! app reads it, the union of the lists (one entry per server, excluded domains left
//! out), the manifest and the health report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use geohash_relays::directory::{normalize_url, server, Platform, RelayDirectory};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Version of the manifest's layout; a reader refuses another one.
pub const SCHEMA: u32 = 1;
pub const MANIFEST: &str = "manifest.json";
pub const UNION: &str = "union.csv";
pub const HEALTH: &str = "health.json";
/// First line of every list, as the apps write it.
pub const HEADER: &str = "Relay URL,Latitude,Longitude";

/// Lowercase hex SHA-256 of the bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// A list as its app would take it, or why the app would refuse it (and keep its
/// previous list): no relay at all, or, for iOS, a host at two places.
pub fn check(csv: &str, platform: Platform) -> Result<RelayDirectory, String> {
    let dir = RelayDirectory::parse(csv, platform);
    if dir.is_empty() {
        return Err("no usable relay".into());
    }
    if let Some(host) = dir.conflict() {
        return Err(format!(
            "host {host} at two places (the iOS app refuses the list)"
        ));
    }
    Ok(dir)
}

/// Host of a normalised address, without scheme, port or path.
fn host(url: &str) -> &str {
    let s = server(url);
    let s = s.split_once("://").map_or(s, |(_, h)| h);
    if let Some(v6) = s.strip_prefix('[') {
        return v6.split(']').next().unwrap_or(v6);
    }
    s.rsplit_once(':').map_or(s, |(h, _)| h)
}

/// Whether the address is in one of `domains` (the domain or one of its subdomains).
pub fn is_excluded(url: &str, domains: &[String]) -> bool {
    let h = host(url).trim_end_matches('.');
    domains.iter().any(|d| {
        let d = d.trim().trim_matches('.').to_lowercase();
        !d.is_empty() && (h == d || h.ends_with(&format!(".{d}")))
    })
}

/// A relay of the union.
#[derive(Debug, Clone, PartialEq)]
pub struct UnionRelay {
    /// Normalised address (`wss://host`).
    pub url: String,
    pub lat: f64,
    pub lon: f64,
    /// The lists that name it.
    pub lists: BTreeSet<String>,
}

/// One entry per server over every list, in address order: the smallest address of the
/// server (the one without a path when there is one), the coordinates of the first list
/// that names it (lists in settings order), and the lists that name it. Relays of
/// `excluded` domains are left out.
pub fn union(lists: &[(&str, &RelayDirectory)], excluded: &[String]) -> Vec<UnionRelay> {
    let mut by_server: BTreeMap<String, UnionRelay> = BTreeMap::new();
    for (name, dir) in lists {
        for r in dir.relays() {
            let Some(url) = normalize_url(&r.url) else {
                continue;
            };
            if is_excluded(&url, excluded) {
                continue;
            }
            let entry = by_server
                .entry(server(&url).to_owned())
                .or_insert_with(|| UnionRelay {
                    url: url.clone(),
                    lat: r.lat,
                    lon: r.lon,
                    lists: BTreeSet::new(),
                });
            if url < entry.url {
                entry.url = url;
            }
            entry.lists.insert((*name).to_owned());
        }
    }
    let mut out: Vec<UnionRelay> = by_server.into_values().collect();
    out.sort_by(|a, b| a.url.cmp(&b.url));
    out
}

/// The union in the apps' list format: header, then `host,lat,lon` (no `wss://`).
pub fn union_csv(relays: &[UnionRelay]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in relays {
        let addr = r.url.strip_prefix("wss://").unwrap_or(&r.url);
        let _ = writeln!(out, "{addr},{},{}", r.lat, r.lon);
    }
    out
}

/// `manifest.json`: what a node reads first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    /// When something in this manifest last changed (RFC 3339, UTC).
    pub generated_at: String,
    pub lists: Vec<ListEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub union: Option<UnionEntry>,
    /// Domain suffixes B2 does not use.
    #[serde(default)]
    pub excluded: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<HealthEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListEntry {
    pub name: String,
    /// `ios` or `android`: the rules to read it with.
    pub platform: String,
    pub file: String,
    pub source: String,
    /// When the file last changed (RFC 3339, UTC).
    pub changed_at: String,
    /// SHA-256 of the file's bytes.
    pub sha256: String,
    /// Relays the app keeps, lines it cannot read, lines it drops as duplicates.
    pub entries: usize,
    pub rejected: usize,
    pub duplicates: usize,
    /// Set while the source's newest list is refused (and why): the file is still the
    /// previous valid one, as the app keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_upstream: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnionEntry {
    pub file: String,
    pub sha256: String,
    pub servers: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthEntry {
    pub file: String,
    pub sha256: String,
    pub checked_at: String,
    pub usable: usize,
    pub refused: usize,
    /// No answer before the time limit: neither usable nor refused.
    pub unknown: usize,
}

impl ListEntry {
    pub fn of(
        name: &str,
        platform: Platform,
        source: &str,
        csv: &str,
        dir: &RelayDirectory,
        changed_at: &str,
    ) -> Self {
        ListEntry {
            name: name.to_owned(),
            platform: platform.as_str().to_owned(),
            file: format!("{name}.csv"),
            source: source.to_owned(),
            changed_at: changed_at.to_owned(),
            sha256: sha256_hex(csv.as_bytes()),
            entries: dir.len(),
            rejected: dir.rejected(),
            duplicates: dir.duplicates(),
            refused_upstream: None,
        }
    }
}

impl Manifest {
    /// The manifest as written: pretty JSON with a final newline.
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a manifest serialises");
        s.push('\n');
        s
    }

    /// Keeps `previous.generated_at` when nothing else changed, so that an unchanged
    /// run writes the same bytes.
    pub fn stamp(mut self, previous: Option<&Manifest>, now: &str) -> Self {
        if let Some(p) = previous {
            self.generated_at = p.generated_at.clone();
            if &self == p {
                return self;
            }
        }
        self.generated_at = now.to_owned();
        self
    }
}

/// `health.json`: the last check of the union's relays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub schema: u32,
    pub checked_at: String,
    /// Always `tor`: relays are only reached through Tor.
    pub through: String,
    /// A test event was written on every relay.
    pub probe: bool,
    /// Every relay answered before the time limit.
    pub complete: bool,
    pub relays: Vec<RelayHealth>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelayHealth {
    pub url: String,
    /// `usable`, `refused` or `unknown` (no NIP-11 document and no probe result).
    pub state: String,
    /// Requirements of A6 not met: refusals make the relay unusable, warnings weaken it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Health {
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a report serialises");
        s.push('\n');
        s
    }

    pub fn count(&self, state: &str) -> usize {
        self.relays.iter().filter(|r| r.state == state).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IOS: &str = "Relay URL,Latitude,Longitude\n\
        relay.example.org,48.85,2.35\n\
        RELAY.example.org:443,48.85,2.35\n\
        relay.primal.net,43.6532,-79.3832\n\
        antiprimal.net,43.6532,-79.3832\n\
        b.example.net,51.5,-0.12\n";
    const ANDROID: &str = "Relay URL,Latitude,Longitude\n\
        relay.example.org,48.8,2.3\n\
        relay.example.org:443,48.8,2.3\n\
        b.example.net/inbox,51.5,-0.12\n\
        premium.primal.net,43.6532,-79.3832\n\
        c.example.com:7447,40.7,-74.0\n\
        not a line\n";

    fn primal() -> Vec<String> {
        vec!["primal.net".into()]
    }

    #[test]
    fn exclusion_is_by_domain() {
        let d = primal();
        assert!(is_excluded("wss://relay.primal.net", &d));
        assert!(is_excluded("wss://premium.primal.net:4443/x", &d));
        assert!(is_excluded("wss://primal.net", &d));
        assert!(!is_excluded("wss://antiprimal.net", &d));
        assert!(!is_excluded("wss://primal.network", &d));
        assert!(!is_excluded("wss://relay.example.org", &[]));
    }

    #[test]
    fn lists_are_checked_as_the_apps_do() {
        let ios = check(IOS, Platform::Ios).unwrap();
        assert_eq!((ios.len(), ios.duplicates(), ios.rejected()), (4, 1, 0));
        let android = check(ANDROID, Platform::Android).unwrap();
        assert_eq!((android.len(), android.rejected()), (5, 1));
        let conflict = "relay.example.org,48.85,2.35\nrelay.example.org,10,10\n";
        assert!(check(conflict, Platform::Ios)
            .unwrap_err()
            .contains("two places"));
        assert!(check(conflict, Platform::Android).is_ok());
        assert!(check("Relay URL,Latitude,Longitude\n", Platform::Android).is_err());
    }

    #[test]
    fn union_has_one_entry_per_server() {
        let ios = check(IOS, Platform::Ios).unwrap();
        let android = check(ANDROID, Platform::Android).unwrap();
        let u = union(&[("ios", &ios), ("android", &android)], &primal());
        let urls: Vec<&str> = u.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "wss://antiprimal.net",
                "wss://b.example.net",
                "wss://c.example.com:7447",
                "wss://relay.example.org",
            ]
        );
        let paris = &u[3];
        assert_eq!(
            (paris.lat, paris.lon),
            (48.85, 2.35),
            "the first list's place"
        );
        assert_eq!(paris.lists.len(), 2);
        assert_eq!(u[2].lists.iter().collect::<Vec<_>>(), ["android"]);
        let csv = union_csv(&u);
        assert!(csv.starts_with("Relay URL,Latitude,Longitude\nantiprimal.net,43.6532,-79.3832\n"));
        // The union reads back as a valid list, with the same servers.
        assert_eq!(check(&csv, Platform::Ios).unwrap().len(), 4);
    }

    #[test]
    fn an_unchanged_manifest_keeps_its_date() {
        let ios = check(IOS, Platform::Ios).unwrap();
        let entry = ListEntry::of("ios", Platform::Ios, "https://x", IOS, &ios, "t0");
        let m = Manifest {
            schema: SCHEMA,
            lists: vec![entry],
            excluded: primal(),
            ..Manifest::default()
        };
        let first = m.clone().stamp(None, "t1");
        assert_eq!(first.generated_at, "t1");
        let again = m.clone().stamp(Some(&first), "t2");
        assert_eq!(again.to_json(), first.to_json());
        let mut changed = m;
        changed.excluded.clear();
        assert_eq!(changed.stamp(Some(&first), "t3").generated_at, "t3");
        let back: Manifest = serde_json::from_str(&first.to_json()).unwrap();
        assert_eq!(back, first);
    }

    /// The frozen lists B2 embeds today (crates/b2-geohash/lists): both valid, and their
    /// union keeps every server but the excluded ones.
    #[test]
    fn real_lists() {
        let ios_csv = include_str!("../../../crates/b2-geohash/lists/ios-online_relays_gps.csv");
        let android_csv = include_str!("../../../crates/b2-geohash/lists/android-nostr_relays.csv");
        let ios = check(ios_csv, Platform::Ios).unwrap();
        let android = check(android_csv, Platform::Android).unwrap();
        let all = union(&[("ios", &ios), ("android", &android)], &[]);
        let kept = union(&[("ios", &ios), ("android", &android)], &primal());
        let primal_servers = all.iter().filter(|r| r.url.ends_with("primal.net")).count();
        assert_eq!(primal_servers, 3, "relay., premium. and antiprimal.net");
        assert_eq!(kept.len(), all.len() - 2, "antiprimal.net stays");
        assert!(kept.iter().all(|r| !is_excluded(&r.url, &primal())));
        assert!(all.len() > ios.len().max(android.len()) / 2);
        assert_eq!(
            check(&union_csv(&kept), Platform::Ios).unwrap().len(),
            kept.len()
        );
    }
}
