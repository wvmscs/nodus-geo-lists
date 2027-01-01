// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The catalogue of relays (`[catalogue]`): the relays known beyond the lists of the apps,
//! for the uses other than geohash (relays between B2 nodes, inboxes, directories,
//! permanent servers).
//!
//! - Sources give addresses, never verdicts: the geohash lists and `[recommended]`, the
//!   relay lists of users (kind 10002, NIP-65) and the reports of monitors (kind 30166,
//!   NIP-66), read on the seeds through Tor. A relay is a candidate only after its own
//!   test.
//! - The addresses come from strangers: `census::relay_url` of geohash-relays refuses
//!   local and private addresses, a user name in the address, and addresses longer than
//!   256 bytes. Only the first 50 relays of one relay list are kept.
//! - The relays of the geohash lists keep their own test (`health.json`, 7 days) and the
//!   catalogue copies their verdicts. The others are tested here, 1/`rotation_days` of
//!   them each run, within `limit_secs`. After 3 tests in a row without an answer, a relay
//!   is tested once in 90 days.
//! - A relay that no source named for 90 days, and that does not answer, leaves the file.
//! - The catalogue never changes the geohash lists nor `dm-relays`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use geohash_relays::census::relay_url;
use geohash_relays::params::{KIND_RELAY_DISCOVERY, KIND_RELAY_LIST};
use geohash_relays::sansio::{Action, EventMeta, FilterSpec, Input, Machine};
use geohash_relays_net::connector::Connector;
use geohash_relays_net::ports::SystemClock;
use geohash_relays_net::runner::Runner;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::probe::{Found, Requirements};

/// The catalogue, in the working directory (never published).
pub const FILE: &str = "catalogue.json";
pub const SCHEMA: u32 = 1;
/// Relays kept from one relay list, at most: one author cannot fill the catalogue.
pub const MAX_PER_LIST: usize = 50;
/// Relays in the catalogue, at most: past it, new addresses wait.
pub const MAX_RELAYS: usize = 20_000;
/// Tests in a row without an answer after which a relay is tested less often.
pub const QUIET_AFTER: u32 = 3;
/// The time between two tests of such a relay, in days.
pub const QUIET_DAYS: i64 = 90;
/// A relay that no source named for this many days, and that does not answer, leaves.
pub const FORGET_DAYS: i64 = 90;
/// Events asked of one seed.
const SEED_LIMIT: u32 = 500;
/// Time allowed to one seed.
const SEED_TIMEOUT_SECS: i64 = 90;
/// Seeds read at the same time.
const SEED_CONCURRENCY: usize = 8;
const DAY: i64 = 86_400;

/// What the sources gave in one run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Discovered {
    /// The relays the relay lists name, with the number of lists (authors) that name each.
    pub named: BTreeMap<String, usize>,
    /// The relays that kind 30166 reports name.
    pub reported: BTreeSet<String>,
    /// The seeds that answered.
    pub seeds_answered: usize,
}

/// The machine that reads the seeds: kinds 10002 and 30166, one subscription per seed.
pub struct Discovery {
    queue: VecDeque<String>,
    reading: BTreeMap<String, i64>,
    finished: BTreeMap<String, bool>,
    /// The newest relay list of each author: (date, id, relays).
    lists: BTreeMap<String, (i64, String, Vec<String>)>,
    /// The relays that the kind 30166 reports of each author name, at most
    /// `MAX_PER_LIST` an author.
    reported: BTreeMap<String, BTreeSet<String>>,
    now: i64,
}

impl Discovery {
    pub fn new(seeds: &[String]) -> Discovery {
        let mut seen = BTreeSet::new();
        Discovery {
            queue: seeds
                .iter()
                .filter_map(|s| relay_url(s))
                .filter(|s| seen.insert(s.clone()))
                .collect(),
            reading: BTreeMap::new(),
            finished: BTreeMap::new(),
            lists: BTreeMap::new(),
            reported: BTreeMap::new(),
            now: 0,
        }
    }

    pub fn filter() -> FilterSpec {
        FilterSpec {
            kinds: vec![KIND_RELAY_LIST, KIND_RELAY_DISCOVERY],
            limit: Some(SEED_LIMIT),
            ..FilterSpec::default()
        }
    }

    pub fn done(&self) -> bool {
        self.queue.is_empty() && self.reading.is_empty()
    }

    /// What the seeds gave.
    pub fn discovered(&self) -> Discovered {
        let mut named: BTreeMap<String, usize> = BTreeMap::new();
        for (_, _, relays) in self.lists.values() {
            for r in relays {
                *named.entry(r.clone()).or_default() += 1;
            }
        }
        Discovered {
            named,
            reported: self.reported.values().flatten().cloned().collect(),
            seeds_answered: self.finished.values().filter(|a| **a).count(),
        }
    }

    fn next(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        while self.reading.len() < SEED_CONCURRENCY {
            let Some(relay) = self.queue.pop_front() else {
                break;
            };
            self.reading.insert(relay.clone(), self.now);
            out.push(Action::Subscribe {
                relay,
                filter: Discovery::filter(),
            });
        }
        out
    }

    fn finish(&mut self, relay: &str, answered: bool) -> Vec<Action> {
        if self.reading.remove(relay).is_none() {
            return Vec::new();
        }
        self.finished.insert(relay.to_owned(), answered);
        let mut out = vec![Action::Unsubscribe {
            relay: relay.to_owned(),
        }];
        out.extend(self.next());
        out
    }

    fn event(&mut self, relay: &str, e: EventMeta) {
        if !self.reading.contains_key(relay) {
            return;
        }
        match e.kind {
            KIND_RELAY_LIST => {
                let mut seen = BTreeSet::new();
                let relays: Vec<String> = e
                    .tag_values("r")
                    .filter_map(relay_url)
                    .filter(|u| seen.insert(u.clone()))
                    .take(MAX_PER_LIST)
                    .collect();
                if relays.is_empty() {
                    return;
                }
                let newer = self
                    .lists
                    .get(&e.pubkey)
                    .is_none_or(|(at, id, _)| (e.created_at, &e.id) > (*at, id));
                if newer {
                    self.lists.insert(e.pubkey, (e.created_at, e.id, relays));
                }
            }
            KIND_RELAY_DISCOVERY => {
                if let Some(u) = e.tag("d").and_then(relay_url) {
                    let of_author = self.reported.entry(e.pubkey).or_default();
                    if of_author.len() < MAX_PER_LIST {
                        of_author.insert(u);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Machine for Discovery {
    fn start(&mut self, now: i64) -> Vec<Action> {
        self.now = now;
        self.next()
    }

    fn handle(&mut self, input: Input) -> Vec<Action> {
        match input {
            Input::Event { relay, event } => {
                self.event(&relay, event);
                Vec::new()
            }
            Input::Eose { relay } => self.finish(&relay, true),
            Input::Failed { relay, .. } => self.finish(&relay, false),
            Input::Tick { now } => {
                self.now = now;
                let late: Vec<String> = self
                    .reading
                    .iter()
                    .filter(|(_, since)| now - **since > SEED_TIMEOUT_SECS)
                    .map(|(r, _)| r.clone())
                    .collect();
                late.iter().flat_map(|r| self.finish(r, false)).collect()
            }
            Input::Ok { .. } | Input::Nip11 { .. } => Vec::new(),
        }
    }
}

/// Reads the seeds through Tor, within `limit`.
pub async fn discover(
    seeds: &[String],
    connector: Arc<dyn Connector>,
    limit: Duration,
) -> Discovered {
    let runner = Runner {
        connector,
        clock: Arc::new(SystemClock),
        fetch: None,
        isolation: "catalogue".into(),
        tick: Duration::from_secs(1),
    };
    let (stop, stop_rx) = watch::channel(false);
    let timeout = stop.clone();
    let timer = tokio::spawn(async move {
        tokio::time::sleep(limit).await;
        let _ = timeout.send(true);
    });
    let machine = runner
        .run(Discovery::new(seeds), stop_rx, move |d: &Discovery| {
            if d.done() {
                let _ = stop.send(true);
            }
        })
        .await;
    timer.abort();
    machine.discovered()
}

/// One relay of the catalogue.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `lists` (geohash or `[recommended]`), `10002`, `30166`.
    pub sources: BTreeSet<String>,
    /// The first time a source named it (Unix seconds).
    pub discovered_at: i64,
    /// The last time a source named it.
    pub named_at: i64,
    /// The relay lists that named it at the last reading.
    #[serde(default)]
    pub lists: usize,
    /// `untested`, `usable`, `refused` or `unknown` (no answer).
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<i64>,
    /// Tests in a row without an answer.
    #[serde(default)]
    pub failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirements: Option<Requirements>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nips: Option<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_test: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// From the NIP-11 document (`limitation.max_message_length`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_message_length: Option<u64>,
    /// The last directory test (kind 10050), for `directory-relays`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<crate::candidates::DirectoryTest>,
    /// The relay is in a geohash list: its test is the one of `health.json`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub geohash: bool,
}

/// `catalogue.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalogue {
    pub schema: u32,
    pub relays: BTreeMap<String, Entry>,
}

impl Catalogue {
    pub fn load(dir: &Path) -> Result<Catalogue> {
        match crate::read_opt(&dir.join(FILE))? {
            Some(t) => serde_json::from_str(&t).context(FILE),
            None => Ok(Catalogue {
                schema: SCHEMA,
                relays: BTreeMap::new(),
            }),
        }
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("the catalogue serialises");
        s.push('\n');
        s
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        crate::write_if_changed(&dir.join(FILE), &self.to_json())?;
        Ok(())
    }

    fn named(&mut self, url: &str, source: &str, now: i64) -> Option<&mut Entry> {
        // The relays of our own lists always enter: strangers cannot block them.
        if source != "lists" && !self.relays.contains_key(url) && self.relays.len() >= MAX_RELAYS {
            return None;
        }
        let e = self.relays.entry(url.to_owned()).or_insert_with(|| Entry {
            discovered_at: now,
            state: "untested".into(),
            ..Entry::default()
        });
        e.sources.insert(source.to_owned());
        e.named_at = now;
        Some(e)
    }

    /// Adds what the sources gave. `lists`: the relays of the geohash lists and of
    /// `[recommended]`; `geohash`: those of the geohash lists.
    pub fn add(
        &mut self,
        found: &Discovered,
        lists: &BTreeSet<String>,
        geohash: &BTreeSet<String>,
        now: i64,
    ) {
        for url in lists {
            self.named(url, "lists", now);
        }
        for (url, n) in &found.named {
            if let Some(e) = self.named(url, "10002", now) {
                e.lists = *n;
            }
        }
        for url in &found.reported {
            self.named(url, "30166", now);
        }
        for (url, e) in self.relays.iter_mut() {
            e.geohash = geohash.contains(url);
            if !lists.contains(url) {
                e.sources.remove("lists");
            }
        }
    }

    /// The relays this run tests: 1/`rotation_days` of those outside the geohash lists,
    /// never tested first, then tested longest ago. A relay without an answer 3 times in
    /// a row waits 90 days after its last test.
    pub fn plan(&self, rotation_days: u32, now: i64) -> Vec<String> {
        let days = i64::from(rotation_days.max(1));
        let own: Vec<(&String, &Entry)> = self.relays.iter().filter(|(_, e)| !e.geohash).collect();
        let size = own.len().div_ceil(days as usize);
        let mut due: Vec<(i64, &String)> = own
            .into_iter()
            .filter(|(_, e)| match e.checked_at {
                None => true,
                Some(t) if e.failures >= QUIET_AFTER => now - t >= QUIET_DAYS * DAY,
                Some(_) => true,
            })
            .map(|(u, e)| (e.checked_at.unwrap_or(i64::MIN), u))
            .collect();
        due.sort();
        due.into_iter().take(size).map(|(_, u)| u.clone()).collect()
    }

    /// Writes the verdict of a test.
    pub fn record(
        &mut self,
        url: &str,
        state: &str,
        found: Found,
        max_message_length: Option<u64>,
        now: i64,
    ) {
        let Some(e) = self.relays.get_mut(url) else {
            return;
        };
        e.checked_at = Some(now);
        e.state = state.to_owned();
        if state == "unknown" {
            e.failures += 1;
            return;
        }
        e.failures = 0;
        e.answered_at = Some(now);
        e.requirements = found.requirements;
        e.nips = found.nips;
        e.write_test = found.write_test;
        e.software = found.software;
        e.version = found.version;
        e.max_message_length = max_message_length;
    }

    /// Copies the verdicts of the geohash relays from `health.json`.
    pub fn copy_health(&mut self, health: &crate::lists::Health) {
        for h in &health.relays {
            let Some(e) = self.relays.get_mut(&h.url) else {
                continue;
            };
            let Some(t) = crate::monitor::unix(&h.checked_at) else {
                continue;
            };
            let new_test = e.checked_at != Some(t);
            e.checked_at = Some(t);
            e.state = h.state.clone();
            if h.state == "unknown" {
                // One failure for each new test without an answer.
                if new_test {
                    e.failures += 1;
                }
            } else {
                e.answered_at = Some(t);
                e.failures = 0;
                e.requirements = h.requirements.clone();
                e.nips = h.nips.clone();
                e.write_test = h.write_test;
                e.max_message_length = h.max_message_length;
            }
        }
    }

    /// Removes the relays that no source named for 90 days and that do not answer.
    pub fn prune(&mut self, now: i64) {
        self.relays.retain(|_, e| {
            let named = !e.sources.is_empty() && now - e.named_at < FORGET_DAYS * DAY;
            let answers = e.state != "unknown" && e.state != "untested";
            named || answers
        });
    }

    /// Relays by state: `usable`, `refused`, `unknown`, `untested`.
    pub fn count(&self, state: &str) -> usize {
        self.relays.values().filter(|e| e.state == state).count()
    }
}

/// A relay of the run has a verdict: the run was complete, or the relay gave its NIP-11
/// document or a result of the write test. Otherwise the time limit kept it from a test:
/// nothing is written, and it stays first in the next plan.
pub fn reached(complete: bool, nip11: bool, probed: bool) -> bool {
    complete || nip11 || probed
}

/// The figures of the catalogue for the metrics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Figures {
    /// (state, relays).
    pub relays: Vec<(&'static str, usize)>,
    /// (use, candidates).
    pub candidates: Vec<(&'static str, usize)>,
}

impl Figures {
    pub fn of(c: &Catalogue) -> Figures {
        Figures {
            relays: ["usable", "refused", "unknown", "untested"]
                .into_iter()
                .map(|s| (s, c.count(s)))
                .collect(),
            candidates: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(pubkey: &str, at: i64, relays: &[&str]) -> EventMeta {
        EventMeta {
            id: format!("{pubkey}{at}"),
            pubkey: pubkey.into(),
            kind: KIND_RELAY_LIST,
            created_at: at,
            tags: relays
                .iter()
                .map(|r| vec!["r".to_owned(), (*r).to_owned()])
                .collect(),
            raw: String::new(),
        }
    }

    fn report(d: &str) -> EventMeta {
        EventMeta {
            id: d.into(),
            pubkey: "m".into(),
            kind: KIND_RELAY_DISCOVERY,
            created_at: 1,
            tags: vec![vec!["d".into(), d.into()]],
            raw: String::new(),
        }
    }

    fn read(events: Vec<EventMeta>) -> Discovered {
        let mut d = Discovery::new(&["wss://seed.example".into()]);
        let start = d.start(0);
        assert_eq!(start.len(), 1);
        for e in events {
            d.handle(Input::Event {
                relay: "wss://seed.example".into(),
                event: e,
            });
        }
        d.handle(Input::Eose {
            relay: "wss://seed.example".into(),
        });
        assert!(d.done());
        d.discovered()
    }

    /// E55: a hostile address is refused.
    #[test]
    fn a_hostile_address_is_refused() {
        let long = format!("wss://{}.example", "a".repeat(300));
        let found = read(vec![list(
            "a",
            1,
            &[
                "wss://localhost",
                "wss://192.168.1.2",
                "wss://10.0.0.1:7447",
                "wss://user@relay.example",
                long.as_str(),
                "wss://good.example",
            ],
        )]);
        assert_eq!(
            found.named.keys().collect::<Vec<_>>(),
            ["wss://good.example"]
        );
    }

    /// E56: one author cannot fill the catalogue; the newest list of an author counts.
    #[test]
    fn one_author_cannot_fill_the_catalogue() {
        let many: Vec<String> = (0..10_000).map(|i| format!("wss://r{i}.example")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let found = read(vec![
            list("a", 2, &refs),
            list("a", 1, &["wss://old.example"]),
            list("b", 1, &["wss://r0.example"]),
            report("wss://reported.example/"),
        ]);
        assert_eq!(found.named.len(), MAX_PER_LIST);
        assert!(!found.named.contains_key("wss://old.example"));
        assert_eq!(found.named["wss://r0.example"], 2);
        assert!(found.reported.contains("wss://reported.example"));
        assert_eq!(found.seeds_answered, 1);
        // The kind 30166 reports of one author: the first 50 relays only.
        let reports: Vec<EventMeta> = (0..500)
            .map(|i| report(&format!("wss://m{i}.example")))
            .collect();
        assert_eq!(read(reports).reported.len(), MAX_PER_LIST);
    }

    /// E59: a run stopped by its time limit writes nothing for the relays it did not reach:
    /// a usable relay stays usable, without a new failure.
    #[test]
    fn the_time_limit_is_not_a_failure() {
        let mut c = Catalogue::default();
        c.add(
            &found(&["wss://u.example"]),
            &BTreeSet::new(),
            &BTreeSet::new(),
            0,
        );
        c.record("wss://u.example", "usable", Found::default(), None, 0);
        // A batch larger than the limit: this relay was not reached.
        if reached(false, false, false) {
            c.record("wss://u.example", "unknown", Found::default(), None, 1);
        }
        assert_eq!(c.relays["wss://u.example"].state, "usable");
        assert_eq!(c.relays["wss://u.example"].failures, 0);
        assert!(
            reached(true, false, false),
            "complete run: no answer is a failure"
        );
        assert!(reached(false, true, false) && reached(false, false, true));
    }

    /// The relays of our lists enter a full catalogue; strangers do not.
    #[test]
    fn a_full_catalogue_still_takes_the_relays_of_the_lists() {
        let mut c = Catalogue::default();
        for i in 0..MAX_RELAYS {
            c.relays
                .insert(format!("wss://x{i}.example"), Entry::default());
        }
        let lists: BTreeSet<String> = ["wss://ours.example".to_owned()].into();
        c.add(&found(&["wss://stranger.example"]), &lists, &lists, 1);
        assert!(c.relays.contains_key("wss://ours.example"));
        assert!(!c.relays.contains_key("wss://stranger.example"));
    }

    fn found(urls: &[&str]) -> Discovered {
        Discovered {
            named: urls.iter().map(|u| ((*u).to_owned(), 1)).collect(),
            reported: BTreeSet::new(),
            seeds_answered: 1,
        }
    }

    /// E54: a source never makes a relay usable.
    #[test]
    fn a_source_never_makes_a_relay_usable() {
        let mut c = Catalogue::default();
        let mut f = found(&[]);
        f.reported.insert("wss://reported.example".into());
        c.add(&f, &BTreeSet::new(), &BTreeSet::new(), 10);
        assert_eq!(c.relays["wss://reported.example"].state, "untested");
        assert_eq!(c.count("usable"), 0);
    }

    /// E53: the geohash relays keep their own test; the catalogue tests the others.
    #[test]
    fn the_geohash_relays_keep_their_rotation() {
        let mut c = Catalogue::default();
        let urls: Vec<String> = (0..3300).map(|i| format!("wss://c{i}.example")).collect();
        let refs: Vec<&str> = urls.iter().map(String::as_str).collect();
        let geohash: BTreeSet<String> = ["wss://g.example".to_owned()].into();
        c.add(&found(&refs), &geohash, &geohash, 10);
        let plan = c.plan(30, 10);
        assert_eq!(plan.len(), 110);
        assert!(!plan.contains(&"wss://g.example".to_owned()));
    }

    /// E59: a relay without an answer is tested less often, then again when it answers.
    #[test]
    fn a_silent_relay_is_tested_less_often() {
        let mut c = Catalogue::default();
        c.add(
            &found(&["wss://s.example"]),
            &BTreeSet::new(),
            &BTreeSet::new(),
            0,
        );
        for day in 0..3 {
            c.record(
                "wss://s.example",
                "unknown",
                Found::default(),
                None,
                day * DAY,
            );
        }
        assert_eq!(c.relays["wss://s.example"].failures, 3);
        assert!(c.plan(1, 3 * DAY).is_empty());
        assert!(c.plan(1, 2 * DAY + 89 * DAY).is_empty());
        assert_eq!(c.plan(1, 2 * DAY + 90 * DAY), ["wss://s.example"]);
        c.record(
            "wss://s.example",
            "usable",
            Found::default(),
            None,
            100 * DAY,
        );
        assert_eq!(c.relays["wss://s.example"].failures, 0);
        assert_eq!(c.plan(1, 101 * DAY), ["wss://s.example"]);
    }

    /// E60: the catalogue does not grow without limit.
    #[test]
    fn the_catalogue_does_not_grow_without_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Catalogue::load(dir.path()).unwrap();
        let f = found(&["wss://a.example", "wss://b.example"]);
        c.add(&f, &BTreeSet::new(), &BTreeSet::new(), 0);
        c.prune(0);
        c.save(dir.path()).unwrap();
        let size = std::fs::metadata(dir.path().join(FILE)).unwrap().len();
        let mut again = Catalogue::load(dir.path()).unwrap();
        again.add(&f, &BTreeSet::new(), &BTreeSet::new(), 0);
        again.prune(0);
        again.save(dir.path()).unwrap();
        assert_eq!(
            std::fs::metadata(dir.path().join(FILE)).unwrap().len(),
            size
        );
        // b answers, a does not; no source names them for 90 days: a leaves.
        again.record("wss://a.example", "unknown", Found::default(), None, DAY);
        again.record("wss://b.example", "usable", Found::default(), None, DAY);
        again.add(&found(&[]), &BTreeSet::new(), &BTreeSet::new(), 91 * DAY);
        again.prune(91 * DAY);
        assert!(!again.relays.contains_key("wss://a.example"));
        assert!(again.relays.contains_key("wss://b.example"));
    }

    #[test]
    fn the_verdicts_of_the_geohash_relays_are_copied() {
        let mut c = Catalogue::default();
        let g: BTreeSet<String> = ["wss://g.example".to_owned()].into();
        c.add(&found(&[]), &g, &g, 0);
        let health = crate::lists::Health {
            schema: 1,
            checked_at: "2026-12-31T05:10:00Z".into(),
            through: "tor".into(),
            rotation_days: 7,
            relays: vec![crate::lists::RelayHealth {
                url: "wss://g.example".into(),
                checked_at: "2026-12-31T05:10:00Z".into(),
                state: "usable".into(),
                nips: Some(vec![1, 42]),
                max_message_length: Some(128 * 1024),
                ..Default::default()
            }],
        };
        c.copy_health(&health);
        let e = &c.relays["wss://g.example"];
        assert_eq!(e.state, "usable");
        // The message size of the NIP-11 document: b2-relays can take the relay.
        assert_eq!(e.max_message_length, Some(128 * 1024));
        assert!(e.geohash);
        assert_eq!(e.nips.as_deref(), Some(&[1, 42][..]));
        // No answer: one failure for each new test, not for each run.
        let mut silent = health.clone();
        silent.relays[0].state = "unknown".into();
        silent.relays[0].checked_at = "2027-01-01T05:10:00Z".into();
        c.copy_health(&silent);
        c.copy_health(&silent);
        assert_eq!(c.relays["wss://g.example"].failures, 1);
        silent.relays[0].checked_at = "2027-01-07T05:10:00Z".into();
        c.copy_health(&silent);
        assert_eq!(c.relays["wss://g.example"].failures, 2);
        let mut back = health.clone();
        back.relays[0].checked_at = "2027-01-14T05:10:00Z".into();
        c.copy_health(&back);
        assert_eq!(c.relays["wss://g.example"].failures, 0);
    }
}
