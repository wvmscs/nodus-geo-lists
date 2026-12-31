// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! What is published, built from the lists without any I/O: the check of a list as its
//! app reads it, the union of the lists (one entry per server), the manifest, and the
//! health report with the part of the union each run checks.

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
/// that names it (lists in settings order), and the lists that name it.
pub fn union(lists: &[(&str, &RelayDirectory)]) -> Vec<UnionRelay> {
    let mut by_server: BTreeMap<String, UnionRelay> = BTreeMap::new();
    for (name, dir) in lists {
        for r in dir.relays() {
            let Some(url) = normalize_url(&r.url) else {
                continue;
            };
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
    pub check: Option<CheckEntry>,
}

/// A published list: the app's list without the relays that refuse B2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListEntry {
    pub name: String,
    /// `ios` or `android`: the rules to read it with.
    pub platform: String,
    pub file: String,
    /// Where the app downloads it.
    pub source: String,
    /// SHA-256 of the published file's bytes.
    pub sha256: String,
    /// When the published file last changed (RFC 3339, UTC).
    pub changed_at: String,
    /// Relays the app's rules keep from the published file.
    pub relays: usize,
    /// Relays of the app's list left out because they refuse B2.
    pub removed: usize,
    /// Set while the source's newest list is refused (and why): the previous valid one
    /// is still used, as the app does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_upstream: Option<String>,
}

/// The state of the tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckEntry {
    /// Always `tor`.
    pub through: String,
    /// Every relay is tested once in this many days.
    pub rotation_days: u32,
    /// Relays tested at least once, refused among them, never tested yet.
    pub tested: usize,
    pub refused: usize,
    pub untested: usize,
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

/// The app's list without the lines of the `refused` relays (normalised addresses): the
/// other lines are kept as they are, in their order, so that the app's rules give the
/// same choice wherever no relay was removed. Returns the list and the relays removed.
pub fn filter(csv: &str, refused: &BTreeSet<String>) -> (String, usize) {
    let mut out = String::with_capacity(csv.len());
    let mut removed = BTreeSet::new();
    for line in csv.split_inclusive('\n') {
        let first = line.split(',').next().unwrap_or("");
        match normalize_url(first) {
            Some(url) if refused.contains(&url) => {
                removed.insert(url);
            }
            _ => out.push_str(line),
        }
    }
    (out, removed.len())
}

/// The refused relays of a report.
pub fn refused(health: Option<&Health>) -> BTreeSet<String> {
    health
        .map(|h| {
            h.relays
                .iter()
                .filter(|r| r.state == "refused")
                .map(|r| r.url.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// `health.json`: the last verdict on each relay of the union. Each run checks only a
/// part of the union ([`plan`]); the other relays keep their last verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub schema: u32,
    /// The last run.
    pub checked_at: String,
    /// Always `tor`: relays are only reached through Tor.
    pub through: String,
    /// Every relay is checked once in this many runs.
    pub rotation_days: u32,
    pub relays: Vec<RelayHealth>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RelayHealth {
    pub url: String,
    /// The place the union gave it when it was checked: a relay that moved is checked
    /// again first.
    pub lat: f64,
    pub lon: f64,
    pub checked_at: String,
    /// A test event was written.
    pub probe: bool,
    /// `usable`, `refused` or `unknown` (no NIP-11 document and no probe result).
    pub state: String,
    /// Requirements of A6 not met: refusals make the relay unusable, warnings weaken it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The requirements as data (NIP-66 `R` tags): absent when the test found nothing
    /// certain, and in a file written before 0.7.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirements: Option<crate::probe::Requirements>,
    /// The NIPs that the NIP-11 document declares; absent without a document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nips: Option<Vec<u32>>,
    /// The write test (kind 20000), when one was made: passed or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_test: Option<bool>,
    /// The largest message the NIP-11 document accepts, in bytes; absent when it does not
    /// say, and in a file written before 0.7.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_message_length: Option<u64>,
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

/// The relays this run checks: `ceil(n / rotation_days)` of the union's `n`, those never
/// checked or whose place changed first, then those checked longest ago, then by address.
/// One run a day checks every relay once in `rotation_days` days, and a relay that comes
/// or moves is checked within a day or two.
pub fn plan(union: &[UnionRelay], previous: Option<&Health>, rotation_days: u32) -> Vec<String> {
    let known: BTreeMap<&str, &RelayHealth> = previous
        .map(|h| h.relays.iter().map(|r| (r.url.as_str(), r)).collect())
        .unwrap_or_default();
    let mut order: Vec<(bool, &str, &str)> = union
        .iter()
        .map(|u| match known.get(u.url.as_str()) {
            Some(h) if h.lat == u.lat && h.lon == u.lon => {
                (true, h.checked_at.as_str(), u.url.as_str())
            }
            _ => (false, "", u.url.as_str()),
        })
        .collect();
    order.sort();
    let days = rotation_days.max(1) as usize;
    let size = union.len().div_ceil(days);
    order
        .into_iter()
        .take(size)
        .map(|(_, _, url)| url.to_owned())
        .collect()
}

/// The new report: this run's verdicts, the previous ones of the relays not checked now,
/// and nothing for the relays gone from the union.
pub fn merge(
    union: &[UnionRelay],
    previous: Option<&Health>,
    fresh: Vec<RelayHealth>,
    now: &str,
    rotation_days: u32,
) -> Health {
    let mut by_url: BTreeMap<String, RelayHealth> = previous
        .map(|h| {
            h.relays
                .iter()
                .map(|r| (r.url.clone(), r.clone()))
                .collect()
        })
        .unwrap_or_default();
    for r in fresh {
        by_url.insert(r.url.clone(), r);
    }
    let in_union: BTreeSet<&str> = union.iter().map(|u| u.url.as_str()).collect();
    Health {
        schema: SCHEMA,
        checked_at: now.to_owned(),
        through: "tor".into(),
        rotation_days,
        relays: by_url
            .into_values()
            .filter(|r| in_union.contains(r.url.as_str()))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IOS: &str = "Relay URL,Latitude,Longitude\n\
        relay.example.org,48.85,2.35\n\
        RELAY.example.org:443,48.85,2.35\n\
        relay.primal.net,43.6532,-79.3832\n\
        b.example.net,51.5,-0.12\n";
    const ANDROID: &str = "Relay URL,Latitude,Longitude\n\
        relay.example.org,48.8,2.3\n\
        relay.example.org:443,48.8,2.3\n\
        b.example.net/inbox,51.5,-0.12\n\
        c.example.com:7447,40.7,-74.0\n\
        not a line\n";

    fn relay(url: &str, lat: f64, checked_at: &str) -> RelayHealth {
        RelayHealth {
            url: url.into(),
            lat,
            lon: 0.0,
            checked_at: checked_at.into(),
            probe: false,
            state: "usable".into(),
            refusals: vec![],
            warnings: vec![],
            ..Default::default()
        }
    }

    fn unit(url: &str, lat: f64) -> UnionRelay {
        UnionRelay {
            url: url.into(),
            lat,
            lon: 0.0,
            lists: BTreeSet::new(),
        }
    }

    #[test]
    fn lists_are_checked_as_the_apps_do() {
        let ios = check(IOS, Platform::Ios).unwrap();
        assert_eq!((ios.len(), ios.duplicates(), ios.rejected()), (3, 1, 0));
        let android = check(ANDROID, Platform::Android).unwrap();
        assert_eq!((android.len(), android.rejected()), (4, 1));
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
        let u = union(&[("ios", &ios), ("android", &android)]);
        let urls: Vec<&str> = u.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "wss://b.example.net",
                "wss://c.example.com:7447",
                "wss://relay.example.org",
                "wss://relay.primal.net",
            ]
        );
        let paris = &u[2];
        assert_eq!(
            (paris.lat, paris.lon),
            (48.85, 2.35),
            "the first list's place"
        );
        assert_eq!(paris.lists.len(), 2);
        assert_eq!(u[1].lists.iter().collect::<Vec<_>>(), ["android"]);
        let csv = union_csv(&u);
        assert!(csv.starts_with("Relay URL,Latitude,Longitude\nb.example.net,51.5,-0.12\n"));
        // The union reads back as a valid list, with the same servers.
        assert_eq!(check(&csv, Platform::Ios).unwrap().len(), 4);
    }

    #[test]
    fn each_run_checks_a_part_new_and_moved_first() {
        let u: Vec<UnionRelay> = (0..14)
            .map(|i| unit(&format!("wss://r{i:02}"), 1.0))
            .collect();
        // Nothing checked yet: 2 a day, by address.
        assert_eq!(plan(&u, None, 7), ["wss://r00", "wss://r01"]);
        assert_eq!(plan(&u, None, 1).len(), 14);
        assert_eq!(plan(&u[..13], None, 7).len(), 2, "rounded up");
        // r00..r12 checked, r13 never, r05 moved since its check: those two first.
        let prev = Health {
            schema: SCHEMA,
            checked_at: "d5".into(),
            through: "tor".into(),
            rotation_days: 7,
            relays: (0..13)
                .map(|i| {
                    relay(
                        &format!("wss://r{i:02}"),
                        if i == 5 { 2.0 } else { 1.0 },
                        "d5",
                    )
                })
                .collect(),
        };
        assert_eq!(plan(&u, Some(&prev), 7), ["wss://r05", "wss://r13"]);
        // Everything known and in place: the checks longest ago first.
        let mut full = prev.clone();
        full.relays[5].lat = 1.0;
        full.relays.push(relay("wss://r13", 1.0, "d5"));
        full.relays[10].checked_at = "d1".into();
        full.relays[3].checked_at = "d2".into();
        assert_eq!(plan(&u, Some(&full), 7), ["wss://r10", "wss://r03"]);
        // A relay gone from the union is dropped; a fresh verdict replaces the old one.
        let h = merge(
            &u[1..],
            Some(&full),
            vec![relay("wss://r06", 1.0, "d10")],
            "d10",
            7,
        );
        assert_eq!(h.relays.len(), 13);
        assert!(h.relays.iter().all(|r| r.url != "wss://r00"));
        assert_eq!(
            h.relays
                .iter()
                .find(|r| r.url == "wss://r06")
                .unwrap()
                .checked_at,
            "d10"
        );
        assert_eq!(
            h.relays
                .iter()
                .find(|r| r.url == "wss://r07")
                .unwrap()
                .checked_at,
            "d5"
        );
        let back: Health = serde_json::from_str(&h.to_json()).unwrap();
        assert_eq!(back, h);
    }

    #[test]
    fn refused_relays_are_left_out_and_nothing_else_changes() {
        let refused: BTreeSet<String> = ["wss://relay.example.org".to_owned()].into();
        let (out, removed) = filter(ANDROID, &refused);
        assert_eq!(removed, 1, "host and host:443 are one relay");
        assert_eq!(
            out,
            "Relay URL,Latitude,Longitude\n\
             b.example.net/inbox,51.5,-0.12\n\
             c.example.com:7447,40.7,-74.0\n\
             not a line\n"
        );
        assert_eq!(filter(IOS, &BTreeSet::new()), (IOS.to_owned(), 0));
    }

    #[test]
    fn an_unchanged_manifest_keeps_its_date() {
        let entry = ListEntry {
            name: "ios".into(),
            platform: "ios".into(),
            file: "ios.csv".into(),
            source: "https://x".into(),
            sha256: sha256_hex(IOS.as_bytes()),
            changed_at: "t0".into(),
            relays: 3,
            removed: 0,
            refused_upstream: None,
        };
        let m = Manifest {
            schema: SCHEMA,
            lists: vec![entry],
            ..Manifest::default()
        };
        let first = m.clone().stamp(None, "t1");
        assert_eq!(first.generated_at, "t1");
        let again = m.clone().stamp(Some(&first), "t2");
        assert_eq!(again.to_json(), first.to_json());
        let mut changed = m;
        changed.lists[0].removed += 1;
        assert_eq!(changed.stamp(Some(&first), "t3").generated_at, "t3");
        let back: Manifest = serde_json::from_str(&first.to_json()).unwrap();
        assert_eq!(back, first);
    }

    /// Copies of the lists B2 embeds (`tests/data/`): both valid, and their
    /// union reads back with every server once.
    #[test]
    fn real_lists() {
        let ios_csv = include_str!("../tests/data/ios.csv");
        let android_csv = include_str!("../tests/data/android.csv");
        let ios = check(ios_csv, Platform::Ios).unwrap();
        let android = check(android_csv, Platform::Android).unwrap();
        let all = union(&[("ios", &ios), ("android", &android)]);
        assert!(all.len() > ios.len().max(android.len()) / 2);
        assert_eq!(
            check(&union_csv(&all), Platform::Ios).unwrap().len(),
            all.len()
        );
        assert_eq!(plan(&all, None, 7).len(), all.len().div_ceil(7));
    }
}
