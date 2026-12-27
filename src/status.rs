// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The state of the service in a few figures, from the working files: the relays tested
//! and waiting, the retention time measured. `geo-lists status` prints them; the state
//! file `geo-lists.prom` carries the same figures for the supervision.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use geohash_relays::directory::{Platform, RelayDirectory};

use crate::lists;
use crate::retention::{self, Class};

/// The classes, in the order they are shown.
pub const CLASSES: [Class; 3] = [Class::Ephemeral, Class::GiftWrap, Class::Nip29];

/// The figures of the working files.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    /// Relays of the union of the geohash lists.
    pub union: usize,
    /// Last verdict of the relays of the union: `usable`, `refused`, `unknown` (no
    /// answer), and those not tested yet.
    pub usable: usize,
    pub refused: usize,
    pub unknown: usize,
    pub untested: usize,
    /// The oldest test of a relay of the union (RFC 3339): every relay was tested since.
    pub oldest_test: Option<String>,
    /// Relays in `retention.json`.
    pub retention_relays: usize,
    /// Per class: relays with a value, and those with 0 among them.
    pub known: BTreeMap<Class, (usize, usize)>,
    /// Witnesses that still follow points.
    pub in_progress: usize,
}

impl Summary {
    pub fn read(state: &Path) -> Result<Summary> {
        let mut s = Summary::default();
        let read = |name: &str| -> Result<Option<String>> {
            let path = state.join(name);
            match std::fs::read_to_string(&path) {
                Ok(t) => Ok(Some(t)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e).with_context(|| path.display().to_string()),
            }
        };
        let union: Vec<String> = read(lists::UNION)?
            .map(|csv| {
                RelayDirectory::parse(&csv, Platform::Ios)
                    .relays()
                    .iter()
                    .filter_map(|r| geohash_relays::directory::normalize_url(&r.url))
                    .collect()
            })
            .unwrap_or_default();
        s.union = union.len();
        let health: Option<lists::Health> = match read(lists::HEALTH)? {
            Some(t) => Some(serde_json::from_str(&t).context("health.json")?),
            None => None,
        };
        let verdicts: BTreeMap<&str, &lists::RelayHealth> = health
            .as_ref()
            .map(|h| h.relays.iter().map(|r| (r.url.as_str(), r)).collect())
            .unwrap_or_default();
        for url in &union {
            match verdicts.get(url.as_str()) {
                Some(r) => {
                    match r.state.as_str() {
                        "usable" => s.usable += 1,
                        "refused" => s.refused += 1,
                        _ => s.unknown += 1,
                    }
                    if s.oldest_test.as_ref().is_none_or(|o| r.checked_at < *o) {
                        s.oldest_test = Some(r.checked_at.clone());
                    }
                }
                None => s.untested += 1,
            }
        }
        if let Some(t) = read(&format!("published/{}", retention::FILE))? {
            let r: retention::Report = serde_json::from_str(&t).context(retention::FILE)?;
            s.retention_relays = r.relays.len();
            for c in CLASSES {
                let values: Vec<u64> = r
                    .relays
                    .iter()
                    .filter_map(|x| x.keep.get(c.key()).copied())
                    .collect();
                let zero = values.iter().filter(|v| **v == 0).count();
                s.known.insert(c, (values.len(), zero));
            }
        }
        let store = retention::Store::load(state)?;
        s.in_progress = store
            .relays
            .values()
            .flat_map(|r| &r.witnesses)
            .filter(|w| !w.done)
            .count();
        Ok(s)
    }

    /// The lines of `geo-lists.prom` for these figures.
    pub fn metrics(&self) -> Vec<(&'static str, &'static str, Vec<String>)> {
        let known = |pick: fn(&(usize, usize)) -> usize| {
            CLASSES
                .iter()
                .map(|c| {
                    let v = self.known.get(c).map_or(0, pick);
                    format!("{{class=\"{}\"}} {v}", c.key())
                })
                .collect()
        };
        vec![
            (
                "geo_lists_union_relays",
                "Relays of the union of the geohash lists, by last verdict.",
                [
                    ("usable", self.usable),
                    ("refused", self.refused),
                    ("unknown", self.unknown),
                    ("untested", self.untested),
                ]
                .iter()
                .map(|(s, n)| format!("{{state=\"{s}\"}} {n}"))
                .collect(),
            ),
            (
                "geo_lists_retention_relays",
                "Relays in retention.json.",
                vec![format!(" {}", self.retention_relays)],
            ),
            (
                "geo_lists_retention_known",
                "Relays with a retention time, by class.",
                known(|k| k.0),
            ),
            (
                "geo_lists_retention_zero",
                "Relays that keep nothing (retention time 0), by class.",
                known(|k| k.1),
            ),
            (
                "geo_lists_retention_witnesses",
                "Witnesses of the retention time that still follow points.",
                vec![format!(" {}", self.in_progress)],
            ),
        ]
    }

    /// The lines of `geo-lists status` for these figures.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![format!(
            "relays: {} in the lists; usable {}, refused {}, no answer {}, not tested yet {}",
            self.union, self.usable, self.refused, self.unknown, self.untested
        )];
        if let Some(o) = &self.oldest_test {
            if self.untested == 0 {
                out.push(format!("oldest test: {o} (every relay was tested since)"));
            } else {
                out.push(format!(
                    "oldest test: {o} (every tested relay was tested since)"
                ));
            }
        }
        let classes: Vec<String> = CLASSES
            .iter()
            .map(|c| {
                let (n, z) = self.known.get(c).copied().unwrap_or_default();
                format!("{} {n} (0: {z})", c.key())
            })
            .collect();
        out.push(format!(
            "retention: {} relays in retention.json; known {}; witnesses in progress {}",
            self.retention_relays,
            classes.join(", "),
            self.in_progress
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_of_the_working_files() {
        let d = tempfile::tempdir().unwrap();
        let state = d.path();
        std::fs::write(
            state.join(lists::UNION),
            "Relay URL,Latitude,Longitude\na.example,1,2\nb.example,3,4\nc.example,5,6\n",
        )
        .unwrap();
        let health = r#"{"schema":1,"checked_at":"x","through":"tor","rotation_days":7,"relays":[
            {"url":"wss://a.example","lat":1,"lon":2,"checked_at":"2026-12-27T05:10:00Z","probe":false,"state":"usable"},
            {"url":"wss://b.example","lat":3,"lon":4,"checked_at":"2026-12-21T05:10:00Z","probe":false,"state":"refused"}]}"#;
        std::fs::write(state.join(lists::HEALTH), health).unwrap();
        std::fs::create_dir_all(state.join("published")).unwrap();
        let report = r#"{"schema":1,"generated_at":"x","relays":[
            {"url":"wss://a.example","measured_at":"x","auth_read":false,"keep":{"ephemeral":240,"1059":0}},
            {"url":"wss://c.example","measured_at":"x","auth_read":false,"keep":{"ephemeral":0}}]}"#;
        std::fs::write(state.join("published").join(retention::FILE), report).unwrap();
        let s = Summary::read(state).unwrap();
        assert_eq!(
            (s.union, s.usable, s.refused, s.unknown, s.untested),
            (3, 1, 1, 0, 1)
        );
        assert_eq!(s.oldest_test.as_deref(), Some("2026-12-21T05:10:00Z"));
        assert_eq!(s.retention_relays, 2);
        assert_eq!(s.known[&Class::Ephemeral], (2, 1));
        assert_eq!(s.known[&Class::GiftWrap], (1, 1));
        assert_eq!(s.known[&Class::Nip29], (0, 0));
        let m = s.metrics();
        assert!(m[0].2.contains(&"{state=\"untested\"} 1".to_owned()));
        assert!(m[2].2.contains(&"{class=\"ephemeral\"} 2".to_owned()));
        assert!(
            s.lines()[1].contains("every tested relay"),
            "{:?}",
            s.lines()
        );
        assert!(s.lines()[2].contains("ephemeral 2 (0: 1)"));
        let all = Summary {
            untested: 0,
            ..s.clone()
        };
        assert!(all.lines()[1].contains("(every relay was tested since)"));
        // Nothing yet: zeros, no error.
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(Summary::read(empty.path()).unwrap(), Summary::default());
    }
}
