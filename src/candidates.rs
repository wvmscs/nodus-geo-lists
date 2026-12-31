// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The candidates of the catalogue for each use, and the directory test.
//!
//! | Use | Required | Sorted by |
//! | --- | --- | --- |
//! | `b2-relays` | No payment, no restricted writes, messages of 64 KiB or more | Ephemeral events accepted, then retention `ephemeral` |
//! | `inbox-relays` | No payment, no restricted writes, NIP-42 | Retention `1059` |
//! | `directory-relays` | No payment, no restricted writes, reading without AUTH, directory test passed | Number of relay lists that name the relay |
//! | `server-relays` | NIP-29 | Retention `nip29` |
//!
//! A relay whose NIP-11 document does not give its message size is not a candidate of
//! `b2-relays`. A relay of `directory-relays` without a directory test yet is « not verified », after
//! those that passed. Ties: more relay lists first, then the address.
//!
//! The directory test writes on the relays of other people: a kind 10050 event with a
//! throwaway key, through Tor; a few seconds later, a reading on a new connection that
//! never answers AUTH; then a request for its deletion (NIP-09, kind 5) with the same key.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use geohash_relays_net::connector::Connector;
use geohash_relays_net::nostr::{Event, Filter};
use geohash_relays_net::relay::{self, ConnState, RelayEvent};
use k256::schnorr::SigningKey;
use serde::{Deserialize, Serialize};

use crate::catalogue::{Catalogue, Entry};
use crate::retention::{Class, Read, Store, Written};

/// The uses of the catalogue: the names of the signed lists.
pub const USES: [&str; 4] = [
    "b2-relays",
    "inbox-relays",
    "directory-relays",
    "server-relays",
];
/// NIP-17 « Relay list for private messages ».
pub const KIND_INBOX_LIST: u32 = 10050;
/// NIP-09 « Event deletion request ».
pub const KIND_DELETION: u32 = 5;
/// The smallest message size of `b2-relays` (64 KiB).
pub const MIN_MESSAGE: u64 = 65_536;
/// The time between the publication and the reading of the directory test.
pub const READ_AFTER: Duration = Duration::from_secs(5);

/// The class of the retention time that sorts the candidates of a use; `None` for
/// `directory-relays`, whose real test is the directory test.
pub fn class_of(use_: &str) -> Option<Class> {
    match use_ {
        "b2-relays" => Some(Class::Ephemeral),
        "inbox-relays" => Some(Class::GiftWrap),
        "server-relays" => Some(Class::Nip29),
        _ => None,
    }
}

/// The result of a directory test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// Accepted, then read again.
    Passed,
    /// Kind 10050 refused.
    KindRefused,
    /// Accepted, but reading needs AUTH.
    AuthToRead,
    /// Accepted, but not found.
    NotFound,
    /// No connection or no answer: tested again at the next rotation.
    Unknown,
}

/// The last directory test of a relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryTest {
    pub outcome: Outcome,
    /// Unix seconds.
    pub at: i64,
}

/// A candidate of a use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    /// The retention time of the class of the use, in seconds.
    pub keep: Option<u64>,
    /// Relay lists that name it.
    pub lists: usize,
    /// `directory-relays`: the directory test passed (`false`: not verified yet).
    pub verified: bool,
}

/// Why a relay is not a candidate of `use_`, or `None` when it is one.
pub fn reason(use_: &str, e: &Entry) -> Option<&'static str> {
    if e.state == "untested" {
        return Some("not tested yet");
    }
    if e.state == "unknown" {
        return Some("no answer at its last test");
    }
    let Some(r) = &e.requirements else {
        return Some("nothing certain (certificate, redirection, or no NIP-11 document)");
    };
    let nip = |n: u32| e.nips.as_deref().unwrap_or_default().contains(&n);
    if use_ == "server-relays" {
        return (!nip(29)).then_some("no NIP-29");
    }
    if r.payment {
        return Some("payment required");
    }
    if r.writes {
        return Some("writes restricted");
    }
    match use_ {
        "b2-relays" => match e.max_message_length {
            None => Some("message size not declared"),
            Some(m) if m < MIN_MESSAGE => Some("messages under 64 KiB"),
            Some(_) => None,
        },
        "inbox-relays" => (!nip(42)).then_some("no NIP-42"),
        "directory-relays" => {
            if r.auth {
                return Some("reading needs AUTH");
            }
            match e.directory.map(|d| d.outcome) {
                Some(Outcome::KindRefused) => Some("directory test: kind 10050 refused"),
                Some(Outcome::AuthToRead) => Some("directory test: reading needs AUTH"),
                Some(Outcome::NotFound) => Some("directory test: event not found"),
                _ => None,
            }
        }
        _ => Some("unknown use"),
    }
}

/// The candidates of `use_`, best first, and the relays left out with their reason.
pub fn of(
    use_: &str,
    cat: &Catalogue,
    store: &Store,
) -> (Vec<Candidate>, Vec<(String, &'static str)>) {
    let class = class_of(use_);
    let mut kept = Vec::new();
    let mut out = Vec::new();
    for (url, e) in &cat.relays {
        if let Some(why) = reason(use_, e) {
            out.push((url.clone(), why));
            continue;
        }
        let keep = class.and_then(|c| store.relays.get(url).and_then(|s| s.keep(c)));
        kept.push((
            e,
            Candidate {
                url: url.clone(),
                keep,
                lists: e.lists,
                verified: e.directory.map(|d| d.outcome) == Some(Outcome::Passed),
            },
        ));
    }
    kept.sort_by(|(ea, a), (eb, b)| {
        let ephemeral = |e: &Entry, c: &Candidate| e.write_test == Some(true) || c.keep > Some(0);
        let first = match use_ {
            "b2-relays" => ephemeral(eb, b).cmp(&ephemeral(ea, a)),
            "directory-relays" => b.verified.cmp(&a.verified),
            _ => std::cmp::Ordering::Equal,
        };
        first
            .then_with(|| match use_ {
                "directory-relays" => std::cmp::Ordering::Equal,
                // Known values first, the largest first.
                _ => b
                    .keep
                    .is_some()
                    .cmp(&a.keep.is_some())
                    .then(b.keep.cmp(&a.keep)),
            })
            .then(b.lists.cmp(&a.lists))
            .then(a.url.cmp(&b.url))
    });
    (kept.into_iter().map(|(_, c)| c).collect(), out)
}

/// The relays whose retention time is measured for the catalogue: the best `measure`
/// candidates of each use that has a class, with that class.
pub fn to_measure(
    cat: &Catalogue,
    store: &Store,
    measure: usize,
) -> BTreeMap<String, BTreeSet<Class>> {
    let mut out: BTreeMap<String, BTreeSet<Class>> = BTreeMap::new();
    if measure == 0 {
        return out;
    }
    for use_ in USES {
        let Some(class) = class_of(use_) else {
            continue;
        };
        for c in of(use_, cat, store).0.into_iter().take(measure) {
            out.entry(c.url).or_default().insert(class);
        }
    }
    out
}

/// The relays that get the directory test in this run: among the best `limit` candidates
/// of `directory-relays`, those without a test in the last `rotation_days` days.
pub fn to_test(
    cat: &Catalogue,
    store: &Store,
    limit: usize,
    rotation_days: u32,
    now: i64,
) -> Vec<String> {
    let period = i64::from(rotation_days) * 86_400;
    of("directory-relays", cat, store)
        .0
        .into_iter()
        .take(limit)
        .filter(|c| {
            cat.relays[&c.url]
                .directory
                .is_none_or(|d| now - d.at >= period)
        })
        .map(|c| c.url)
        .collect()
}

/// The relays, as the directory test sees them.
pub trait Network: Send + Sync {
    /// Sends `event`; `key` answers AUTH.
    fn publish(
        &self,
        url: &str,
        event: Event,
        key: SigningKey,
    ) -> impl Future<Output = Written> + Send;
    /// Asks for `filter` on a new connection that never answers AUTH.
    fn read(&self, url: &str, filter: Filter) -> impl Future<Output = Read> + Send;
}

/// The directory test of one relay.
pub async fn directory_test<N: Network>(net: &N, url: &str, now: i64, wait: Duration) -> Outcome {
    let key = crate::retention::new_key();
    let event = Event::signed(
        &key,
        now,
        KIND_INBOX_LIST,
        vec![vec!["relay".into(), url.to_owned()]],
        String::new(),
    );
    let id = event.id.clone();
    let outcome = match net.publish(url, event.clone(), key.clone()).await {
        Written::Accepted => {
            tokio::time::sleep(wait).await;
            let filter = Filter {
                kinds: vec![KIND_INBOX_LIST],
                authors: vec![event.pubkey.clone()],
                limit: Some(5),
                ..Filter::default()
            };
            let read = net.read(url, filter).await;
            if read.found.contains(&id) {
                Outcome::Passed
            } else if read.auth_asked {
                Outcome::AuthToRead
            } else if read.answered {
                Outcome::NotFound
            } else {
                Outcome::Unknown
            }
        }
        Written::Refused(_) => Outcome::KindRefused,
        Written::NoAnswer | Written::Unreachable => return Outcome::Unknown,
    };
    // The deletion request, signed by the key of the event. The relay can ignore it.
    let deletion = Event::signed(
        &key,
        now,
        KIND_DELETION,
        vec![
            vec!["e".into(), id],
            vec!["k".into(), KIND_INBOX_LIST.to_string()],
        ],
        String::new(),
    );
    if outcome != Outcome::KindRefused {
        let _ = net.publish(url, deletion, key).await;
    }
    outcome
}

/// The relays reached through Tor.
pub struct Relays {
    pub tor: Arc<dyn Connector>,
}

const CONNECT: Duration = Duration::from_secs(60);
const ANSWER: Duration = Duration::from_secs(30);

impl Network for Relays {
    async fn publish(&self, url: &str, event: Event, key: SigningKey) -> Written {
        // The same exchange as the witnesses of the retention time.
        use crate::retention::Network as _;
        crate::retention::Relays {
            tor: self.tor.clone(),
        }
        .write(url, event, key)
        .await
    }

    async fn read(&self, url: &str, filter: Filter) -> Read {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let wanted = filter.clone();
        // No key: the connection never answers AUTH.
        let _handle = relay::spawn(
            url.to_owned(),
            "directory-test".to_owned(),
            vec![filter],
            self.tor.clone(),
            tx,
            None,
        );
        let mut out = Read::default();
        let mut until = tokio::time::Instant::now() + CONNECT;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(until) => return out,
                ev = rx.recv() => match ev {
                    Some(RelayEvent::State { state: ConnState::Connected, .. }) => {
                        until = tokio::time::Instant::now() + ANSWER;
                    }
                    Some(RelayEvent::State { state: ConnState::Abandoned { reason }, .. }) => {
                        out.auth_asked |= reason.starts_with("auth");
                        out.refused = true;
                        return out;
                    }
                    Some(RelayEvent::Event { event, .. }) => {
                        if wanted.matches(&event) {
                            out.found.insert(event.id);
                        }
                    }
                    Some(RelayEvent::Eose { .. }) => {
                        out.answered = true;
                        return out;
                    }
                    Some(RelayEvent::Closed { reason, .. }) => {
                        out.auth_asked |= reason.starts_with("auth-required:");
                        out.refused = true;
                        return out;
                    }
                    Some(_) => {}
                    None => return out,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Requirements;
    use std::sync::Mutex;

    fn entry(state: &str, nips: &[u32], r: Requirements) -> Entry {
        Entry {
            state: state.into(),
            requirements: Some(r),
            nips: Some(nips.to_vec()),
            ..Entry::default()
        }
    }

    fn free() -> Requirements {
        Requirements {
            auth: false,
            payment: false,
            writes: false,
            pow: Some(false),
        }
    }

    /// E58: one relay for each reason to be left out, and the order of the others.
    #[test]
    fn the_table_of_the_candidates() {
        let mut cat = Catalogue::default();
        let mut add = |url: &str, e: Entry| {
            cat.relays.insert(url.into(), e);
        };
        add(
            "wss://untested",
            Entry {
                state: "untested".into(),
                ..Entry::default()
            },
        );
        add(
            "wss://silent",
            Entry {
                state: "unknown".into(),
                ..Entry::default()
            },
        );
        add(
            "wss://uncertain",
            Entry {
                state: "refused".into(),
                ..Entry::default()
            },
        );
        add(
            "wss://paid",
            entry(
                "refused",
                &[42],
                Requirements {
                    payment: true,
                    ..free()
                },
            ),
        );
        add(
            "wss://closed",
            entry(
                "refused",
                &[42],
                Requirements {
                    writes: true,
                    ..free()
                },
            ),
        );
        let mut small = entry("usable", &[1], free());
        small.max_message_length = Some(1000);
        add("wss://small", small);
        let mut auth = entry(
            "refused",
            &[42, 29],
            Requirements {
                auth: true,
                ..free()
            },
        );
        auth.lists = 9;
        add("wss://auth", auth);
        let mut a = entry("usable", &[1, 42], free());
        a.lists = 3;
        a.max_message_length = Some(MIN_MESSAGE);
        add("wss://a", a);
        let mut b = entry("usable", &[1, 42], free());
        b.lists = 5;
        b.write_test = Some(true);
        b.max_message_length = Some(128 * 1024);
        add("wss://b", b);
        let mut refused = entry("usable", &[1], free());
        refused.directory = Some(DirectoryTest {
            outcome: Outcome::KindRefused,
            at: 1,
        });
        add("wss://no10050", refused);
        let mut passed = entry("usable", &[1], free());
        passed.directory = Some(DirectoryTest {
            outcome: Outcome::Passed,
            at: 1,
        });
        add("wss://passed", passed);
        let mut store = Store::default();
        // a keeps kind 1059 longer than the others: first of inbox-relays.
        store.relays.insert("wss://a".into(), {
            let mut s = crate::retention::RelayState::default();
            let mut w = crate::retention::Witness::refused(Class::GiftWrap, 0);
            w.refused = false;
            w.value = Some(86_400);
            s.witnesses.push(w);
            s
        });
        let urls =
            |u: &str| -> Vec<String> { of(u, &cat, &store).0.into_iter().map(|c| c.url).collect() };
        assert_eq!(urls("b2-relays"), ["wss://b", "wss://a"]);
        assert_eq!(urls("inbox-relays"), ["wss://a", "wss://auth", "wss://b"]);
        assert_eq!(
            urls("directory-relays"),
            ["wss://passed", "wss://b", "wss://a", "wss://small"]
        );
        assert_eq!(urls("server-relays"), ["wss://auth"]);
        let (_, left) = of("directory-relays", &cat, &store);
        let why: BTreeMap<String, &str> = left.into_iter().collect();
        assert_eq!(why["wss://untested"], "not tested yet");
        assert_eq!(why["wss://silent"], "no answer at its last test");
        assert!(why["wss://uncertain"].starts_with("nothing certain"));
        assert_eq!(why["wss://paid"], "payment required");
        assert_eq!(why["wss://closed"], "writes restricted");
        assert_eq!(why["wss://auth"], "reading needs AUTH");
        assert_eq!(why["wss://no10050"], "directory test: kind 10050 refused");
        let (_, left) = of("b2-relays", &cat, &store);
        assert!(left.contains(&("wss://small".into(), "messages under 64 KiB")));
        assert!(left.contains(&("wss://passed".into(), "message size not declared")));
    }

    /// E61: `measure` limits the relays measured; 0: none.
    #[test]
    fn measure_covers_at_most_measure_candidates() {
        let mut cat = Catalogue::default();
        for i in 0..30 {
            let mut e = entry("usable", &[42, 29], free());
            e.max_message_length = Some(MIN_MESSAGE);
            cat.relays.insert(format!("wss://r{i:02}"), e);
        }
        let store = Store::default();
        assert!(to_measure(&cat, &store, 0).is_empty());
        let m = to_measure(&cat, &store, 20);
        assert_eq!(m.len(), 20);
        assert_eq!(
            m["wss://r00"],
            [Class::Ephemeral, Class::GiftWrap, Class::Nip29].into()
        );
        assert!(to_test(&cat, &store, 0, 30, 0).is_empty());
        assert_eq!(to_test(&cat, &store, 5, 30, 0).len(), 5);
        // A result, Unknown included, waits for the next rotation.
        cat.relays.get_mut("wss://r00").unwrap().directory = Some(DirectoryTest {
            outcome: Outcome::Unknown,
            at: 0,
        });
        let urls = to_test(&cat, &store, 5, 30, 86_400);
        assert!(!urls.contains(&"wss://r00".to_owned()));
        assert!(to_test(&cat, &store, 5, 30, 30 * 86_400).contains(&"wss://r00".to_owned()));
    }

    /// A call to the simulated relay: its name, the event sent, the filter read.
    type Call = (String, Option<Event>, Option<Filter>);

    /// A simulated relay for the directory test.
    struct Fake {
        publish: Written,
        found: bool,
        auth: bool,
        answered: bool,
        log: Mutex<Vec<Call>>,
        key: Mutex<Option<String>>,
        id: Mutex<Option<String>>,
    }

    impl Fake {
        fn new(publish: Written, found: bool, auth: bool, answered: bool) -> Fake {
            Fake {
                publish,
                found,
                auth,
                answered,
                log: Mutex::default(),
                key: Mutex::default(),
                id: Mutex::default(),
            }
        }
    }

    impl Network for Fake {
        async fn publish(&self, _url: &str, event: Event, key: SigningKey) -> Written {
            let first = self
                .key
                .lock()
                .unwrap()
                .replace(crate::recommended::public_hex(&key));
            if let Some(k) = first {
                assert_eq!(k, crate::recommended::public_hex(&key), "the same key");
            }
            self.log
                .lock()
                .unwrap()
                .push(("publish".into(), Some(event.clone()), None));
            if event.kind == KIND_DELETION {
                Written::Accepted
            } else if self.found {
                *self.id.lock().unwrap() = Some(event.id.clone());
                self.publish.clone()
            } else {
                self.publish.clone()
            }
        }

        async fn read(&self, _url: &str, filter: Filter) -> Read {
            self.log
                .lock()
                .unwrap()
                .push(("read".into(), None, Some(filter.clone())));
            let mut r = Read {
                answered: self.answered,
                auth_asked: self.auth,
                ..Read::default()
            };
            assert_eq!(filter.kinds, [KIND_INBOX_LIST]);
            if let Some(id) = self.id.lock().unwrap().clone() {
                r.found.insert(id);
            }
            r
        }
    }

    /// E62: each row of the table « Directory test », and the deletion request.
    #[tokio::test(start_paused = true)]
    async fn the_directory_test() {
        let cases = [
            (
                Fake::new(Written::Accepted, true, false, true),
                Outcome::Passed,
            ),
            (
                Fake::new(Written::Refused("blocked: kind".into()), false, false, true),
                Outcome::KindRefused,
            ),
            (
                Fake::new(Written::Accepted, false, true, false),
                Outcome::AuthToRead,
            ),
            (
                Fake::new(Written::Accepted, false, false, true),
                Outcome::NotFound,
            ),
            (
                Fake::new(Written::Unreachable, false, false, false),
                Outcome::Unknown,
            ),
        ];
        for (fake, want) in cases {
            assert_eq!(
                directory_test(&fake, "wss://x", 100, READ_AFTER).await,
                want
            );
            let log = fake.log.lock().unwrap();
            let first = log[0].1.as_ref().unwrap();
            assert_eq!(first.kind, KIND_INBOX_LIST);
            if want == Outcome::Passed || want == Outcome::NotFound || want == Outcome::AuthToRead {
                assert_eq!(log[1].0, "read");
                let deletion = log[2].1.as_ref().unwrap();
                assert_eq!(deletion.kind, KIND_DELETION);
                assert_eq!(deletion.tag_value("e"), Some(first.id.as_str()));
                assert_eq!(deletion.pubkey, first.pubkey);
            }
        }
    }
}
