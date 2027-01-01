// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The NIP-66 monitor: the verdicts of geo-lists, published on Nostr.
//!
//! - One kind 30166 event for each relay tested, when the verdict says something certain
//!   (`event_of`). Its date is the time of the test, also when it is sent again later.
//! - One announcement (kind 10166), one profile (kind 0) and one relay list (kind 10002)
//!   for the monitor key. They are signed again only when they change, content included.
//! - The events go through Tor to the relays of `[monitor] relays`, at most
//!   `events_per_sec` a second to one relay. A refusal does not stop the next events.
//!   `rate-limited:` stops the relay for this run; the rest waits for the next run.
//! - `monitor-state.json` keeps, for each destination relay, the date accepted for each
//!   event. The next run sends again what was not accepted, while the verdict is less than
//!   one rotation old.
//! - The monitor key comes from `B2_MONITOR_SECRET` (environment or token file). It is not
//!   the key of the lists, and no command prints it.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use geohash_relays::directory::normalize_url;
use geohash_relays_net::connector::Connector;
use geohash_relays_net::nostr::Event;
use geohash_relays_net::relay::{self, ConnState, RelayEvent};
use k256::schnorr::SigningKey;
use serde::{Deserialize, Serialize};

use crate::config::Monitor;
use crate::probe::Requirements;

/// NIP-66 « Relay discovery ».
pub const KIND_DISCOVERY: u32 = 30166;
/// NIP-66 « Relay monitor announcement ».
pub const KIND_ANNOUNCEMENT: u32 = 10166;
pub const KIND_PROFILE: u32 = 0;
/// NIP-65 « Relay list metadata ».
pub const KIND_RELAY_LIST: u32 = 10002;
/// The variable of the monitor key (64 hex digits).
pub const SECRET: &str = "B2_MONITOR_SECRET";
/// The state of the deliveries, in the working directory.
pub const STATE: &str = "monitor-state.json";
const DAY: i64 = 86_400;
/// Time allowed to connect to a destination relay.
const CONNECT: Duration = Duration::from_secs(60);
/// Time allowed to a destination relay to answer one event.
const ANSWER: Duration = Duration::from_secs(20);

/// A relay as tested, from `health.json` or from the catalogue.
#[derive(Debug, Clone, PartialEq)]
pub struct Tested<'a> {
    pub url: &'a str,
    /// The time of the test (Unix seconds).
    pub checked_at: i64,
    /// `usable`, `refused` or `unknown`.
    pub state: &'a str,
    pub requirements: Option<&'a Requirements>,
    pub nips: Option<&'a [u32]>,
    pub write_test: Option<bool>,
    /// The rotation of this relay, in days (geohash or catalogue).
    pub rotation_days: u32,
}

impl<'a> Tested<'a> {
    /// A relay of `health.json`.
    pub fn of_health(h: &'a crate::lists::RelayHealth, rotation_days: u32) -> Option<Self> {
        Some(Tested {
            url: &h.url,
            checked_at: unix(&h.checked_at)?,
            state: &h.state,
            requirements: h.requirements.as_ref(),
            nips: h.nips.as_deref(),
            write_test: h.write_test,
            rotation_days,
        })
    }
}

impl<'a> Tested<'a> {
    /// A relay of the catalogue, once tested.
    pub fn of_entry(
        url: &'a str,
        e: &'a crate::catalogue::Entry,
        rotation_days: u32,
    ) -> Option<Self> {
        Some(Tested {
            url,
            checked_at: e.checked_at?,
            state: &e.state,
            requirements: e.requirements.as_ref(),
            nips: e.nips.as_deref(),
            write_test: e.write_test,
            rotation_days,
        })
    }
}

/// An RFC 3339 date as Unix seconds.
pub fn unix(date: &str) -> Option<i64> {
    time::OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|d| d.unix_timestamp())
}

/// The `d` tag of a relay: its address with a final `/` (RFC 3986, section 6). `None` for
/// an address with a path: the path was put in lower case, so the address can be wrong.
pub fn d_tag(url: &str) -> Option<String> {
    let url = normalize_url(url)?;
    let (_, rest) = url.split_once("://")?;
    if rest.contains('/') {
        return None;
    }
    Some(format!("{url}/"))
}

/// `tor` for an `.onion` host, else `clearnet`.
fn network(d: &str) -> &'static str {
    let host = d.split_once("://").map_or(d, |(_, r)| r);
    let host = host.trim_end_matches('/');
    let host = host.rsplit_once(':').map_or(host, |(h, p)| {
        if p.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    if host.ends_with(".onion") {
        "tor"
    } else {
        "clearnet"
    }
}

/// The tags of the kind 30166 event of a relay, or `None` when its verdict publishes
/// nothing: no answer, a certificate or a redirection refused, nothing certain, or an
/// address with a path.
pub fn tags_of(t: &Tested) -> Option<Vec<Vec<String>>> {
    if t.state == "unknown" || (t.requirements.is_none() && t.write_test.is_none()) {
        return None;
    }
    let d = d_tag(t.url)?;
    let tag = |a: &str, b: String| vec![a.to_owned(), b];
    let mut tags = vec![tag("d", d.clone()), tag("n", network(&d).to_owned())];
    if let Some(r) = t.requirements {
        let flag = |name: &str, on: bool| tag("R", format!("{}{name}", if on { "" } else { "!" }));
        tags.push(flag("auth", r.auth));
        tags.push(flag("payment", r.payment));
        tags.push(flag("writes", r.writes));
        if let Some(pow) = r.pow {
            tags.push(flag("pow", pow));
        }
    }
    for n in t.nips.unwrap_or_default() {
        tags.push(tag("N", n.to_string()));
    }
    if let Some(passed) = t.write_test {
        tags.push(tag("k", format!("{}20000", if passed { "" } else { "!" })));
    }
    let expiration = t.checked_at + 2 * i64::from(t.rotation_days) * DAY;
    tags.push(tag("expiration", expiration.to_string()));
    Some(tags)
}

/// The kind 30166 event of a relay, signed at the time of its test.
pub fn event_of(key: &SigningKey, t: &Tested) -> Option<Event> {
    let tags = tags_of(t)?;
    Some(Event::signed(
        key,
        t.checked_at,
        KIND_DISCOVERY,
        tags,
        String::new(),
    ))
}

/// The event of `kind`: `previous` when its tags and content are the same, else a new one
/// signed `now`.
fn keep_or_sign(
    key: &SigningKey,
    kind: u32,
    tags: Vec<Vec<String>>,
    content: String,
    previous: Option<&Event>,
    now: i64,
) -> Event {
    let pubkey = crate::recommended::public_hex(key);
    if let Some(p) = previous {
        if p.kind == kind
            && p.pubkey == pubkey
            && p.tags == tags
            && p.content == content
            && p.verify().is_ok()
        {
            return p.clone();
        }
    }
    Event::signed(key, now, kind, tags, content)
}

/// The announcement, the profile and the relay list of the monitor. `frequency`: the
/// time between two tests of one relay, in seconds.
pub fn own_events(
    key: &SigningKey,
    settings: &Monitor,
    frequency: i64,
    probe: bool,
    previous: &BTreeMap<u32, Event>,
    now: i64,
) -> Vec<Event> {
    let mut announcement = vec![vec!["frequency".to_owned(), frequency.to_string()]];
    let checks: &[&str] = if probe {
        &["nip11", "open", "read", "write"]
    } else {
        &["nip11"]
    };
    announcement.extend(checks.iter().map(|c| vec!["c".to_owned(), (*c).to_owned()]));
    let profile = serde_json::json!({ "name": settings.name, "about": settings.about });
    let relays = settings
        .relays
        .iter()
        .map(|r| vec!["r".to_owned(), r.clone()])
        .collect();
    [
        (KIND_ANNOUNCEMENT, announcement, String::new()),
        (KIND_PROFILE, Vec::new(), profile.to_string()),
        (KIND_RELAY_LIST, relays, String::new()),
    ]
    .into_iter()
    .map(|(kind, tags, content)| keep_or_sign(key, kind, tags, content, previous.get(&kind), now))
    .collect()
}

/// What the monitor remembers between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The last announcement, profile and relay list, by kind.
    #[serde(default)]
    pub own: BTreeMap<u32, Event>,
    /// For each destination relay: the date accepted for each event, by its key (the `d`
    /// tag, or `kind:<n>` for the events of the monitor).
    #[serde(default)]
    pub accepted: BTreeMap<String, BTreeMap<String, i64>>,
}

impl State {
    pub fn load(dir: &Path) -> Result<State> {
        match crate::read_opt(&dir.join(STATE))? {
            Some(t) => serde_json::from_str(&t).context(STATE),
            None => Ok(State::default()),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut s = serde_json::to_string_pretty(self).expect("the state serialises");
        s.push('\n');
        crate::write_if_changed(&dir.join(STATE), &s)?;
        Ok(())
    }

    /// Keeps only the destinations of the settings and the events still known.
    pub fn prune(&mut self, destinations: &[String], keys: &BTreeSet<String>) {
        self.accepted
            .retain(|d, _| destinations.iter().any(|x| x == d));
        for events in self.accepted.values_mut() {
            events.retain(|k, _| k.starts_with("kind:") || keys.contains(k));
        }
    }
}

/// The key of an event in the state.
pub fn key_of(e: &Event) -> String {
    match e.tag_value("d") {
        Some(d) if e.kind == KIND_DISCOVERY => d.to_owned(),
        _ => format!("kind:{}", e.kind),
    }
}

/// The events that `destination` has not accepted yet, the events of the monitor first.
/// A relay verdict older than its rotation is not sent any more.
pub fn waiting<'a>(
    state: &State,
    destination: &str,
    own: &'a [Event],
    relays: &'a [(Event, u32)],
    now: i64,
) -> Vec<&'a Event> {
    let done = state.accepted.get(destination);
    let new = |e: &Event| done.and_then(|d| d.get(&key_of(e))) != Some(&e.created_at);
    own.iter()
        .filter(|e| new(e))
        .chain(
            relays
                .iter()
                .filter(|(e, days)| now - e.created_at < i64::from(*days) * DAY)
                .map(|(e, _)| e)
                .filter(|e| new(e)),
        )
        .collect()
}

/// The answer of a destination relay to one event.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Accepted,
    Refused(String),
    /// No answer in time, or no connection.
    Silent,
}

/// A destination relay, as the monitor sees it.
pub trait Destination: Send {
    fn send(&mut self, event: Event) -> impl Future<Output = Answer> + Send;
}

/// The outcome of the deliveries of one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub accepted: usize,
    pub refused: usize,
    pub waiting: usize,
    /// Destination relays of the settings, and those that answered.
    pub relays: usize,
    pub reached: usize,
}

/// Sends `events` to one destination, at most `per_sec` a second. `accept` gets each
/// accepted event. Returns (accepted, refused, waiting) and whether the relay answered.
pub async fn deliver<D: Destination>(
    dest: &mut D,
    events: &[&Event],
    per_sec: u32,
    mut accept: impl FnMut(&Event),
) -> (usize, usize, usize, bool) {
    let interval = Duration::from_secs(1) / per_sec.max(1);
    let (mut accepted, mut refused, mut answered) = (0, 0, false);
    for (i, e) in events.iter().enumerate() {
        let start = tokio::time::Instant::now();
        match dest.send((*e).clone()).await {
            Answer::Accepted => {
                answered = true;
                accepted += 1;
                accept(e);
            }
            Answer::Refused(m) if m.starts_with("rate-limited:") => {
                eprintln!("monitor: rate limited, the rest waits for the next run: {m}");
                return (accepted, refused, events.len() - i, true);
            }
            Answer::Refused(m) => {
                answered = true;
                refused += 1;
                eprintln!("monitor: event {} refused: {m}", key_of(e));
            }
            Answer::Silent => {
                // A relay that does not answer would hold every next event for its time
                // limit: the rest waits for the next run.
                return (accepted, refused, events.len() - i, answered);
            }
        }
        tokio::time::sleep_until(start + interval).await;
    }
    (accepted, refused, 0, answered)
}

/// A destination relay reached through Tor, one connection for the run.
pub struct Live {
    handle: relay::RelayHandle,
    rx: tokio::sync::mpsc::UnboundedReceiver<RelayEvent>,
    connected: bool,
    closed: bool,
}

impl Live {
    pub fn connect(url: &str, key: &SigningKey, tor: Arc<dyn Connector>) -> Live {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let handle = relay::spawn(
            url.to_owned(),
            "monitor".to_owned(),
            Vec::new(),
            tor,
            tx,
            Some(key.clone()),
        );
        Live {
            handle,
            rx,
            connected: false,
            closed: false,
        }
    }
}

impl Destination for Live {
    async fn send(&mut self, event: Event) -> Answer {
        if self.closed {
            return Answer::Silent;
        }
        let id = event.id.clone();
        self.handle.publish(event);
        let mut until = tokio::time::Instant::now() + if self.connected { ANSWER } else { CONNECT };
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(until) => return Answer::Silent,
                ev = self.rx.recv() => match ev {
                    Some(RelayEvent::State { state: ConnState::Connected, .. }) => {
                        self.connected = true;
                        until = tokio::time::Instant::now() + ANSWER;
                    }
                    Some(RelayEvent::State { state: ConnState::Abandoned { reason }, .. }) => {
                        self.closed = true;
                        return Answer::Refused(reason);
                    }
                    Some(RelayEvent::Ok { id: got, accepted, message, .. }) if got == id => {
                        return if accepted || message.starts_with("duplicate") {
                            Answer::Accepted
                        } else {
                            Answer::Refused(message)
                        };
                    }
                    Some(_) => {}
                    None => {
                        self.closed = true;
                        return Answer::Silent;
                    }
                },
            }
        }
    }
}

/// Reads the monitor key: `B2_MONITOR_SECRET` of the environment, else its line in the
/// token file. Refused when it is the key of the lists.
pub fn secret(settings: &Path) -> Result<SigningKey> {
    let text = match std::env::var(SECRET) {
        Ok(t) if !t.trim().is_empty() => t,
        _ => crate::config::env_line(settings, SECRET)?
            .with_context(|| format!("{SECRET} is missing: run geo-lists keygen --monitor"))?,
    };
    let key = crate::recommended::key_from_hex(&text)
        .map_err(|_| anyhow::anyhow!("{SECRET}: 64 hex digits expected"))?;
    if let Ok(Some(lists)) = crate::recommended::secret(settings) {
        if lists.to_bytes() == key.to_bytes() {
            bail!("{SECRET} is the key of the lists: the monitor needs its own key");
        }
    }
    Ok(key)
}

/// What one monitor step needs, besides the verdicts.
pub struct Step<'a> {
    pub settings: &'a Monitor,
    pub key: &'a SigningKey,
    /// The working directory.
    pub dir: &'a Path,
    /// The longest rotation, in seconds (`frequency` of kind 10166).
    pub frequency: i64,
    /// The write test is on (`[check] probe`).
    pub probe: bool,
    pub now: i64,
}

/// One monitor step: signs the events and sends them to each destination. `tested`: the
/// verdicts to publish.
pub async fn run<D: Destination>(
    step: &Step<'_>,
    tested: &[Tested<'_>],
    mut connect: impl FnMut(&str) -> D,
) -> Result<Report> {
    let Step {
        settings,
        key,
        dir,
        frequency,
        probe,
        now,
    } = *step;
    let mut state = State::load(dir)?;
    let own = own_events(key, settings, frequency, probe, &state.own, now);
    state.own = own.iter().map(|e| (e.kind, e.clone())).collect();
    let relays: Vec<(Event, u32)> = tested
        .iter()
        .filter_map(|t| event_of(key, t).map(|e| (e, t.rotation_days)))
        .collect();
    // A verdict already accepted keeps its date: the event signed again for it is the
    // same, so a run with the same verdicts sends nothing.
    let keys: BTreeSet<String> = relays.iter().map(|(e, _)| key_of(e)).collect();
    state.prune(&settings.relays, &keys);
    let mut report = Report {
        relays: settings.relays.len(),
        ..Report::default()
    };
    for url in &settings.relays {
        let events = waiting(&state, url, &own, &relays, now);
        if events.is_empty() {
            report.reached += 1;
            continue;
        }
        let mut dest = connect(url);
        let done = state.accepted.entry(url.clone()).or_default();
        let (a, r, w, answered) = deliver(&mut dest, &events, settings.events_per_sec, |e| {
            done.insert(key_of(e), e.created_at);
        })
        .await;
        report.accepted += a;
        report.refused += r;
        report.waiting += w;
        report.reached += usize::from(answered);
        if !answered {
            eprintln!("monitor: {url}: no answer");
        }
    }
    state.save(dir)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn key() -> SigningKey {
        crate::retention::new_key()
    }

    fn req(auth: bool) -> Requirements {
        Requirements {
            auth,
            payment: false,
            writes: false,
            pow: Some(false),
        }
    }

    fn tested<'a>(url: &'a str, state: &'a str, r: Option<&'a Requirements>) -> Tested<'a> {
        Tested {
            url,
            checked_at: 1_798_610_000,
            state,
            requirements: r,
            nips: None,
            write_test: None,
            rotation_days: 7,
        }
    }

    /// E39: one form of `d` for one server.
    #[test]
    fn one_form_for_one_server() {
        for a in ["host", "wss://HOST", "host:443", "host/", "wss://host/"] {
            assert_eq!(d_tag(a).as_deref(), Some("wss://host/"), "{a}");
        }
        assert_eq!(d_tag("host:7447").as_deref(), Some("wss://host:7447/"));
        assert_eq!(d_tag("host/inbox"), None);
        assert_eq!(network("ws://abc.onion/"), "tor");
        assert_eq!(network("ws://abc.onion:80/"), "tor");
        assert_eq!(network("wss://host/"), "clearnet");
    }

    /// E38: each verdict gives its event, or none.
    #[test]
    fn each_verdict_gives_its_event() {
        let ok = req(false);
        let auth = req(true);
        let t = tags_of(&tested("wss://a.example", "usable", Some(&ok))).unwrap();
        assert_eq!(t[0], ["d", "wss://a.example/"]);
        assert_eq!(t[1], ["n", "clearnet"]);
        assert_eq!(t[2], ["R", "!auth"]);
        assert_eq!(t[5], ["R", "!pow"]);
        assert_eq!(t.last().unwrap()[0], "expiration");
        assert_eq!(
            t.last().unwrap()[1],
            (1_798_610_000 + 14 * 86_400).to_string()
        );
        let t = tags_of(&tested("wss://a.example", "refused", Some(&auth))).unwrap();
        assert_eq!(t[2], ["R", "auth"]);
        // Kind 20000 refused in the write test.
        let mut k = tested("wss://a.example", "refused", None);
        k.write_test = Some(false);
        let t = tags_of(&k).unwrap();
        assert!(t.iter().any(|x| x == &["k", "!20000"]));
        assert!(!t.iter().any(|x| x[0] == "R"));
        // Certificate or redirection, no answer, path: no event.
        assert_eq!(tags_of(&tested("wss://a.example", "refused", None)), None);
        assert_eq!(
            tags_of(&tested("wss://a.example", "unknown", Some(&ok))),
            None
        );
        assert_eq!(
            tags_of(&tested("wss://a.example/x", "usable", Some(&ok))),
            None
        );
        // Payment and proof of work required.
        let paid = Requirements {
            payment: true,
            pow: Some(true),
            ..req(false)
        };
        let t = tags_of(&tested("wss://a.example", "refused", Some(&paid))).unwrap();
        assert!(t.iter().any(|x| x == &["R", "payment"]));
        assert!(t.iter().any(|x| x == &["R", "pow"]));
        // Kind 20000 accepted in the write test.
        let mut k = tested("wss://a.example", "usable", Some(&ok));
        k.write_test = Some(true);
        let t = tags_of(&k).unwrap();
        assert!(t.iter().any(|x| x == &["k", "20000"]));
        // The NIPs of the document.
        let mut n = tested("wss://a.example", "usable", Some(&ok));
        n.nips = Some(&[1, 42]);
        let t = tags_of(&n).unwrap();
        assert!(t.iter().any(|x| x == &["N", "42"]));
    }

    /// E42: `k` only after a write test; the checks of the announcement too.
    #[test]
    fn k_and_checks_only_after_a_write_test() {
        let ok = req(false);
        let t = tags_of(&tested("wss://a.example", "usable", Some(&ok))).unwrap();
        assert!(!t.iter().any(|x| x[0] == "k"));
        let m = Monitor::default();
        let own = own_events(&key(), &m, 604_800, false, &BTreeMap::new(), 5);
        let c: Vec<&str> = own[0]
            .tags
            .iter()
            .filter(|t| t[0] == "c")
            .map(|t| t[1].as_str())
            .collect();
        assert_eq!(c, ["nip11"]);
        let own = own_events(&key(), &m, 604_800, true, &BTreeMap::new(), 5);
        assert_eq!(own[0].tags.iter().filter(|t| t[0] == "c").count(), 4);
        assert_eq!(own[0].tags[0], ["frequency", "604800"]);
    }

    /// E40: another reader understands the events.
    #[test]
    fn another_reader_understands_them() {
        let k = key();
        let r = Requirements {
            auth: true,
            payment: false,
            writes: true,
            pow: Some(false),
        };
        let mut t = tested("wss://a.example", "refused", Some(&r));
        t.write_test = Some(false);
        let e = event_of(&k, &t).unwrap();
        assert!(e.verify().is_ok());
        let report = geohash_relays::a2::Report::parse(&e.meta(), &e.content).unwrap();
        assert_eq!(report.relay, "wss://a.example");
        assert_eq!(report.requirements.get("auth"), Some(&true));
        assert_eq!(report.requirements.get("writes"), Some(&true));
        assert_eq!(report.requirements.get("payment"), Some(&false));
        assert!(report.refused_kinds.contains(&20000));
        assert_eq!(report.network.as_deref(), Some("clearnet"));
        assert_eq!(report.created_at, 1_798_610_000);
    }

    /// E44: the events of the monitor are signed again only when they change.
    #[test]
    fn signed_again_only_on_a_change() {
        let k = key();
        let mut m = Monitor {
            relays: vec!["wss://r.example".into()],
            ..Monitor::default()
        };
        let first = own_events(&k, &m, 604_800, false, &BTreeMap::new(), 10);
        let prev: BTreeMap<u32, Event> = first.iter().map(|e| (e.kind, e.clone())).collect();
        let again = own_events(&k, &m, 604_800, false, &prev, 20);
        assert_eq!(first, again);
        m.about = "Another text.".into();
        let changed = own_events(&k, &m, 604_800, false, &prev, 30);
        assert_eq!(changed[0], first[0]);
        assert_ne!(changed[1], first[1]);
        assert_eq!(changed[1].created_at, 30);
        assert_eq!(changed[2], first[2]);
        assert_eq!(changed[2].tags, [["r", "wss://r.example"]]);
    }

    /// A destination relay that answers from a script and keeps the arrival times.
    struct Fake {
        answers: Vec<Answer>,
        got: Arrivals,
    }

    impl Destination for Fake {
        async fn send(&mut self, event: Event) -> Answer {
            self.got
                .lock()
                .unwrap()
                .push((tokio::time::Instant::now(), event));
            if self.answers.is_empty() {
                Answer::Accepted
            } else {
                self.answers.remove(0)
            }
        }
    }

    type Arrivals = Arc<Mutex<Vec<(tokio::time::Instant, Event)>>>;

    fn fake(answers: Vec<Answer>) -> (Fake, Arrivals) {
        let got = Arc::new(Mutex::new(Vec::new()));
        (
            Fake {
                answers,
                got: got.clone(),
            },
            got,
        )
    }

    fn events(n: usize) -> Vec<Event> {
        let k = key();
        let ok = req(false);
        (0..n)
            .map(|i| {
                let url = format!("wss://r{i}.example");
                event_of(&k, &tested(&url, "usable", Some(&ok))).unwrap()
            })
            .collect()
    }

    /// E45: at most `events_per_sec` events a second to one relay.
    #[tokio::test(start_paused = true)]
    async fn paced_sender() {
        let all = events(5);
        let refs: Vec<&Event> = all.iter().collect();
        let (mut d, got) = fake(vec![]);
        let out = deliver(&mut d, &refs, 2, |_| {}).await;
        assert_eq!(out, (5, 0, 0, true));
        let times: Vec<_> = got.lock().unwrap().iter().map(|(t, _)| *t).collect();
        for w in times.windows(2) {
            assert!(
                w[1] - w[0] >= Duration::from_millis(500),
                "{:?}",
                w[1] - w[0]
            );
        }
    }

    /// E46: a refusal does not stop the next events; `rate-limited:` stops the relay.
    #[tokio::test(start_paused = true)]
    async fn refusals_and_rate_limit() {
        let all = events(4);
        let refs: Vec<&Event> = all.iter().collect();
        let (mut d, _) = fake(vec![Answer::Refused("blocked: no".into())]);
        assert_eq!(deliver(&mut d, &refs, 1, |_| {}).await, (3, 1, 0, true));
        let (mut d, got) = fake(vec![
            Answer::Accepted,
            Answer::Refused("rate-limited: slow down".into()),
        ]);
        assert_eq!(deliver(&mut d, &refs, 1, |_| {}).await, (1, 0, 3, true));
        assert_eq!(got.lock().unwrap().len(), 2);
        let (mut d, _) = fake(vec![Answer::Silent]);
        assert_eq!(deliver(&mut d, &refs, 1, |_| {}).await, (0, 0, 4, false));
    }

    fn health(urls: &[&str]) -> Vec<crate::lists::RelayHealth> {
        urls.iter()
            .map(|u| crate::lists::RelayHealth {
                url: (*u).to_owned(),
                checked_at: "2026-12-31T05:10:00Z".into(),
                state: "usable".into(),
                requirements: Some(req(false)),
                ..Default::default()
            })
            .collect()
    }

    async fn one_run(
        dir: &Path,
        k: &SigningKey,
        h: &[crate::lists::RelayHealth],
        answers: Vec<Answer>,
        now: i64,
    ) -> (Report, Vec<Event>) {
        let m = Monitor {
            enabled: true,
            relays: vec!["wss://dest.example".into()],
            ..Monitor::default()
        };
        let tested: Vec<Tested> = h.iter().filter_map(|x| Tested::of_health(x, 7)).collect();
        let (d, got) = fake(answers);
        let mut d = Some(d);
        let step = Step {
            settings: &m,
            key: k,
            dir,
            frequency: 604_800,
            probe: false,
            now,
        };
        let r = run(&step, &tested, |_| d.take().unwrap()).await.unwrap();
        let sent = got.lock().unwrap().iter().map(|(_, e)| e.clone()).collect();
        (r, sent)
    }

    /// E41 and E50: a failed send is sent again with the same date; the state does not
    /// grow, and a relay removed from the lists leaves it.
    #[tokio::test(start_paused = true)]
    async fn sent_again_with_its_date_and_the_state_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let k = key();
        let now = unix("2026-12-31T06:00:00Z").unwrap();
        let h = health(&["wss://a.example", "wss://b.example"]);
        // The first relay event is refused: it waits.
        let (r, sent) = one_run(
            dir.path(),
            &k,
            &h,
            vec![
                Answer::Accepted,
                Answer::Accepted,
                Answer::Accepted,
                Answer::Refused("error: later".into()),
            ],
            now,
        )
        .await;
        assert_eq!(sent.len(), 5);
        assert_eq!((r.accepted, r.refused, r.reached), (4, 1, 1));
        let (_, again) = one_run(dir.path(), &k, &h, vec![], now + 86_400).await;
        assert_eq!(again.len(), 1, "only the refused event");
        assert_eq!(again[0].created_at, sent[3].created_at);
        assert_eq!(again[0].tag_value("d"), sent[3].tag_value("d"));
        let size = std::fs::metadata(dir.path().join(STATE)).unwrap().len();
        let (_, none) = one_run(dir.path(), &k, &h, vec![], now + 2 * 86_400).await;
        assert!(none.is_empty());
        assert_eq!(
            std::fs::metadata(dir.path().join(STATE)).unwrap().len(),
            size
        );
        let fewer = health(&["wss://a.example"]);
        one_run(dir.path(), &k, &fewer, vec![], now + 3 * 86_400).await;
        let s = State::load(dir.path()).unwrap();
        let keys: Vec<&String> = s.accepted["wss://dest.example"].keys().collect();
        assert!(keys.contains(&&"wss://a.example/".to_owned()));
        assert!(!keys.contains(&&"wss://b.example/".to_owned()));
    }

    /// E43: a `health.json` of 0.6.2 loads, and gives no event.
    #[test]
    fn an_old_health_file_gives_no_event() {
        let old = r#"{"schema":1,"checked_at":"2026-12-28T05:10:00Z","through":"tor","rotation_days":7,
            "relays":[{"url":"wss://a.example","lat":1.0,"lon":2.0,"checked_at":"2026-12-28T05:10:00Z",
            "probe":false,"state":"refused","refusals":["R5 AuthRequired"]}]}"#;
        let h: crate::lists::Health = serde_json::from_str(old).unwrap();
        let t = Tested::of_health(&h.relays[0], 7).unwrap();
        assert_eq!(event_of(&key(), &t), None);
    }

    /// A verdict older than its rotation is not sent any more.
    #[test]
    fn an_old_verdict_is_not_sent() {
        let all = events(1);
        let relays = vec![(all[0].clone(), 7u32)];
        let now = all[0].created_at + 7 * DAY;
        assert!(waiting(&State::default(), "wss://d", &[], &relays, now).is_empty());
        assert_eq!(
            waiting(&State::default(), "wss://d", &[], &relays, now - 1).len(),
            1
        );
    }
}
