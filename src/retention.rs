// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! Retention time of the relays (`retention.json`): how long each relay keeps an event of
//! each class. The relay scan writes one witness per class on each relay it checks, then
//! asks for it again at fixed ages (the points). The retention time of a class is the
//! largest age at which the relay still gave the witness back. The values are published
//! as they are.
//!
//! - Classes: `ephemeral` (kinds 20000-29999), `1059` (NIP-59 envelope), `nip29` (kind 9
//!   of a NIP-29 group).
//! - Witnesses: kind 29420 without tags and with empty content (T); the presence kind
//!   20001 in the probe cell (P) only when the relay refuses T; kind 1059 with `p` = the
//!   measure key and content encrypted for it (NIP-44); kind 9 in a hidden, closed
//!   measurement group of each server relay.
//! - The measure key is new at each scan of a relay. It is not the key of the lists. The
//!   key of a measurement group is derived from the key of the lists and is never written.
//! - Everything here is decided without I/O; [`Network`] and [`Clock`] give the relays and
//!   the time ([`Relays`] and [`SystemClock`] in a run, fakes in the tests).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use geohash_relays_net::connector::Connector;
use geohash_relays_net::nostr::{hex_decode, hex_encode, Event, Filter};
use geohash_relays_net::relay::{self, ConnState, RelayEvent};
use k256::schnorr::SigningKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The published file, next to the geohash lists.
pub const FILE: &str = "retention.json";
/// The witnesses in progress, in the working directory (never published).
pub const STATE: &str = "retention-state.json";
/// `platform` of the file's entry in the manifest.
pub const PLATFORM: &str = "retention";
/// `name` and `source` of the file's entry in the manifest.
pub const NAME: &str = "retention";
pub const SOURCE: &str = "geo-lists";
/// Version of the file's layout.
pub const SCHEMA: u32 = 1;

/// Witness T.
pub const KIND_WITNESS: u32 = 29420;
/// Presence P: used only when the relay refuses T.
pub const KIND_PRESENCE: u32 = 20001;
pub const KIND_GIFT_WRAP: u32 = 1059;
pub const KIND_GROUP_MESSAGE: u32 = 9;
pub const KIND_CREATE_GROUP: u32 = 9007;
/// The cell of P: the probe cell of A6, in the open sea.
pub use geohash_relays::params::A6_PROBE_CELL as PRESENCE_CELL;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 86_400;

/// Points of the class `ephemeral`: during the run of the scan, then at the runs of the
/// following days.
pub const EPHEMERAL_POINTS: [i64; 10] = [
    30,
    MINUTE,
    2 * MINUTE,
    4 * MINUTE,
    8 * MINUTE,
    15 * MINUTE,
    30 * MINUTE,
    HOUR,
    DAY,
    7 * DAY,
];
/// Points of the classes `1059` and `nip29`.
pub const KEPT_POINTS: [i64; 8] = [
    HOUR,
    DAY,
    2 * DAY,
    4 * DAY,
    7 * DAY,
    14 * DAY,
    30 * DAY,
    60 * DAY,
];
/// A relay of the recommended lists only gets new witnesses when its last ones are
/// `rotation_days` days old, less this margin: the runs start at a fixed time.
pub const MARGIN: i64 = HOUR;
/// Time a run gives to the measure, from its start.
pub const RUN_LIMIT: i64 = 65 * MINUTE;
/// Smallest time between two requests (REQ) to the same relay.
pub const MIN_GAP: i64 = 30;
/// `since` and `until` of a request: the witness's `created_at` ± this.
pub const WINDOW: i64 = 60;
/// Time to wait for the answer to a witness (`OK`), once connected.
pub const ANSWER: Duration = Duration::from_secs(10);
/// Time to wait for the end of a request (`EOSE`), once connected.
pub const READ: Duration = Duration::from_secs(30);
/// Time to wait for a connection through Tor.
pub const CONNECT: Duration = Duration::from_secs(60);
/// Largest proof of work (NIP-13) computed for a relay; above it, the witness is not
/// written.
pub const MAX_POW: u32 = 26;
/// `info` of the key of a measurement group (HKDF-SHA256 of the key of the lists),
/// followed by the relay's address.
pub const GROUP_INFO: &str = "geo-lists nip29 measure";

/// A class of events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Class {
    #[serde(rename = "ephemeral")]
    Ephemeral,
    #[serde(rename = "1059")]
    GiftWrap,
    #[serde(rename = "nip29")]
    Nip29,
}

impl Class {
    /// The key of the class in `keep`.
    pub fn key(self) -> &'static str {
        match self {
            Class::Ephemeral => "ephemeral",
            Class::GiftWrap => "1059",
            Class::Nip29 => "nip29",
        }
    }

    pub fn points(self) -> &'static [i64] {
        match self {
            Class::Ephemeral => &EPHEMERAL_POINTS,
            Class::GiftWrap | Class::Nip29 => &KEPT_POINTS,
        }
    }
}

/// One witness, written once, read at its points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Witness {
    pub class: Class,
    /// Kind of the event written; 0 when the relay refused every witness of the class.
    pub kind: u32,
    /// Id of the event written.
    #[serde(default)]
    pub id: String,
    /// Public key that signed it (hex).
    #[serde(default)]
    pub author: String,
    /// The measure key (hex), to answer the relay's AUTH; none for `nip29` (the key of
    /// the group is derived again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// The measurement group, for `nip29`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub created_at: i64,
    /// Index of the next point in [`Class::points`].
    #[serde(default)]
    pub next: usize,
    /// Largest age, in seconds, at which the relay gave the witness back; `None`: not
    /// known (no point read yet, or a value cannot be given).
    #[serde(default)]
    pub value: Option<u64>,
    /// The witness follows no more point: absent at a point, its last point read, or
    /// refused.
    #[serde(default)]
    pub done: bool,
    /// Refused: the relay refused the witness, or its reading after AUTH. No value.
    #[serde(default)]
    pub refused: bool,
    /// Its last point was passed over (relay not reached): it follows no more point, but
    /// counts as a witness in progress (its value can only raise the published value).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last_skipped: bool,
}

impl Witness {
    /// A witness that the relay refused: the class has no value until a newer witness.
    pub fn refused(class: Class, created_at: i64) -> Self {
        Witness {
            class,
            kind: 0,
            id: String::new(),
            author: String::new(),
            secret: None,
            group: None,
            created_at,
            next: 0,
            value: None,
            done: true,
            refused: true,
            last_skipped: false,
        }
    }

    /// Finished: absent at a point, its last point read, or refused.
    pub fn finished(&self) -> bool {
        self.done && !self.last_skipped
    }

    /// The time from which its next point may be read.
    pub fn due_at(&self) -> Option<i64> {
        if self.done {
            return None;
        }
        let p = *self.class.points().get(self.next)?;
        Some(self.created_at + p)
    }

    /// The point to read at `now`: the last one that is due (points missed in between
    /// are passed over).
    pub fn point_at(&self, now: i64) -> Option<usize> {
        if self.done {
            return None;
        }
        let points = self.class.points();
        (self.next..points.len())
            .rev()
            .find(|&i| self.created_at + points[i] <= now)
    }

    /// Notes the reading of point `i`, made at its age or later.
    pub fn record(&mut self, i: usize, returned: bool) {
        let points = self.class.points();
        if returned {
            // Read at an age of the point or more: the value is the point.
            self.value = Some(points[i] as u64);
            self.next = i + 1;
            self.done = self.next >= points.len();
        } else {
            // Absent at the first point: the relay does not keep. Absent later without a
            // point read before: the value is not known.
            if self.value.is_none() && i == 0 {
                self.value = Some(0);
            }
            self.done = true;
        }
    }

    /// Point `i` could not be read (relay not reached, no answer): passed over, the
    /// value does not change.
    pub fn skip(&mut self, i: usize) {
        self.next = i + 1;
        self.done = self.next >= self.class.points().len();
        self.last_skipped = self.done;
    }

    /// The reading was refused after AUTH: no value.
    pub fn refuse(&mut self) {
        self.value = None;
        self.done = true;
        self.refused = true;
    }

    /// The filter that finds it again.
    pub fn filter(&self) -> Filter {
        let mut f = Filter {
            kinds: vec![self.kind],
            since: Some(self.created_at - WINDOW),
            until: Some(self.created_at + WINDOW),
            authors: vec![self.author.clone()],
            ..Filter::default()
        };
        if let Some(g) = &self.group {
            f.tags.insert('h', vec![g.clone()]);
        }
        f
    }
}

/// What is known of one relay.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RelayState {
    /// When the scan last wrote its witnesses (Unix seconds).
    #[serde(default)]
    pub last_write: Option<i64>,
    /// When a point was last read (Unix seconds).
    #[serde(default)]
    pub measured_at: Option<i64>,
    /// The relay asked for AUTH (NIP-42) to read, at its last reading.
    #[serde(default)]
    pub auth_read: bool,
    /// The measurement group exists on this relay.
    #[serde(default)]
    pub group_created: bool,
    #[serde(default)]
    pub witnesses: Vec<Witness>,
    /// The relay is measured only for the catalogue: it is not in `retention.json`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub catalogue_only: bool,
}

impl RelayState {
    /// The value of `class`: that of the newest witness that is finished; a newer witness
    /// replaces it as soon as it proves more. Without a finished witness: the largest
    /// value proven.
    pub fn keep(&self, class: Class) -> Option<u64> {
        let of_class = || self.witnesses.iter().filter(move |w| w.class == class);
        let finished = of_class()
            .filter(|w| w.finished())
            .max_by_key(|w| w.created_at);
        let base = finished.and_then(|w| if w.refused { None } else { w.value });
        let since = finished.map_or(i64::MIN, |w| w.created_at);
        let newer = of_class()
            .filter(|w| !w.finished() && w.created_at > since)
            .filter_map(|w| w.value)
            .max();
        match (base, newer) {
            (Some(b), Some(n)) => Some(b.max(n)),
            (b, n) => b.or(n),
        }
    }

    /// Forgets the witnesses that can no longer change a value: those older than the
    /// newest finished witness of their class.
    pub fn prune(&mut self) {
        let newest: BTreeMap<Class, i64> =
            self.witnesses
                .iter()
                .filter(|w| w.finished())
                .fold(BTreeMap::new(), |mut m, w| {
                    let e = m.entry(w.class).or_insert(w.created_at);
                    *e = (*e).max(w.created_at);
                    m
                });
        self.witnesses.retain(|w| match newest.get(&w.class) {
            Some(&t) => w.created_at > t || (w.finished() && w.created_at == t),
            None => true,
        });
        // Two finished witnesses of the same second: one is enough.
        let mut seen = BTreeSet::new();
        self.witnesses
            .retain(|w| !w.finished() || seen.insert((w.class, w.created_at)));
    }
}

/// The witnesses of every relay, kept between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    pub relays: BTreeMap<String, RelayState>,
}

impl Store {
    pub fn load(state: &Path) -> Result<Store> {
        let path = state.join(STATE);
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).with_context(|| path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
            Err(e) => Err(e).with_context(|| path.display().to_string()),
        }
    }

    /// Written to a temporary file, then renamed.
    pub fn save(&self, state: &Path) -> Result<()> {
        let path = state.join(STATE);
        let tmp = path.with_extension("tmp");
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        // The measure keys are in it: readable by this account only.
        {
            use std::io::Write as _;
            use std::os::unix::fs::OpenOptionsExt as _;
            let _ = std::fs::remove_file(&tmp);
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)
                .with_context(|| tmp.display().to_string())?;
            f.write_all(text.as_bytes())
                .with_context(|| tmp.display().to_string())?;
        }
        std::fs::rename(&tmp, &path).with_context(|| path.display().to_string())?;
        Ok(())
    }
}

/// A relay to measure in this run.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// Normalised address (`wss://host`).
    pub url: String,
    /// Its classes: the union over the lists that name it.
    pub classes: BTreeSet<Class>,
    /// Write new witnesses in this run.
    pub write: bool,
    /// Proof of work (NIP-13) the relay asks for, in bits (its NIP-11 document).
    pub pow: u32,
}

/// The relays of the lists, and those to write on in this run.
pub struct Plan<'a> {
    /// The relays of the geohash lists (normalised).
    pub geohash: &'a BTreeSet<String>,
    /// The relays the scan checked in this run, accepted by A6, with the proof of work
    /// of their NIP-11 document.
    pub checked: &'a BTreeMap<String, u32>,
    /// The relays of the recommended lists, with their classes.
    pub recommended: &'a BTreeMap<String, BTreeSet<Class>>,
    /// The candidates of the catalogue to measure, with their classes (`[catalogue]
    /// measure`). They follow their rotation, like the recommended relays.
    pub catalogue: &'a BTreeMap<String, BTreeSet<Class>>,
    /// Every relay is measured once in this many days.
    pub rotation_days: u32,
}

impl Plan<'_> {
    /// The relays to measure. A relay of the geohash lists gets new witnesses when the
    /// scan checks it; a relay of the recommended lists, also when its last witnesses are
    /// `rotation_days` old (even if it is in the geohash lists too). A relay that keeps witnesses in progress is read. The relays
    /// that are in no list leave the store.
    pub fn targets(&self, store: &mut Store, now: i64) -> Vec<Target> {
        let mut all: BTreeMap<String, BTreeSet<Class>> = BTreeMap::new();
        for url in self.geohash {
            all.entry(url.clone())
                .or_default()
                .extend([Class::Ephemeral, Class::GiftWrap]);
        }
        for (url, classes) in self.recommended.iter().chain(self.catalogue) {
            all.entry(url.clone()).or_default().extend(classes);
        }
        store.relays.retain(|url, _| all.contains_key(url));
        for url in all.keys() {
            let only = !self.geohash.contains(url) && !self.recommended.contains_key(url);
            match store.relays.get_mut(url) {
                Some(s) => s.catalogue_only = only,
                None if only => {
                    store.relays.insert(
                        url.clone(),
                        RelayState {
                            catalogue_only: true,
                            ..RelayState::default()
                        },
                    );
                }
                None => {}
            }
        }
        let period = i64::from(self.rotation_days) * DAY - MARGIN;
        all.into_iter()
            .filter_map(|(url, classes)| {
                let state = store.relays.get(&url);
                // A relay of the recommended lists follows its rotation even when it is
                // also in the geohash lists: the scan may not test it for days, or A6 may
                // refuse it.
                let by_scan = self.geohash.contains(&url) && self.checked.contains_key(&url);
                let by_rotation = (self.recommended.contains_key(&url)
                    || self.catalogue.contains_key(&url))
                    && state
                        .and_then(|s| s.last_write)
                        .is_none_or(|t| now - t >= period);
                let write = by_scan || by_rotation;
                let reading = state.is_some_and(|s| s.witnesses.iter().any(|w| !w.done));
                (write || reading).then(|| Target {
                    pow: self.checked.get(&url).copied().unwrap_or(0),
                    url,
                    classes,
                    write,
                })
            })
            .collect()
    }
}

/// The relay's answer to a witness.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    Accepted,
    Refused(String),
    /// Connected, but no answer in time.
    NoAnswer,
    /// Not reached: nothing is concluded.
    Unreachable,
}

/// The outcome of a request (REQ).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    /// Ids of the events given.
    pub found: BTreeSet<String>,
    /// The request ended (EOSE).
    pub answered: bool,
    /// The relay asked for AUTH to read.
    pub auth_asked: bool,
    /// The relay refused the request.
    pub refused: bool,
}

/// The relays, as the measure sees them.
pub trait Network: Send + Sync + 'static {
    /// Sends `event`; `key` answers AUTH.
    fn write(
        &self,
        url: &str,
        event: Event,
        key: SigningKey,
    ) -> impl Future<Output = Written> + Send;
    /// Asks for `filters` (one request) and waits for its end; `key` answers AUTH.
    fn read(
        &self,
        url: &str,
        filters: Vec<Filter>,
        key: SigningKey,
    ) -> impl Future<Output = Read> + Send;
}

/// The time, in Unix seconds.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> i64;
    fn sleep_until(&self, t: i64) -> impl Future<Output = ()> + Send;
}

/// The system's clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        geohash_relays_net::nostr::unix_now()
    }

    async fn sleep_until(&self, t: i64) {
        let wait = (t - self.now()).max(0) as u64;
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

/// A new measure key.
pub fn new_key() -> SigningKey {
    SigningKey::random(&mut rand_core::OsRng)
}

fn public_hex(key: &SigningKey) -> String {
    hex_encode(&key.verifying_key().to_bytes())
}

fn key_from_hex(hex: &str) -> Option<SigningKey> {
    SigningKey::from_bytes(&hex_decode(hex)?).ok()
}

/// The key of the measurement group of `url`, from the key of the lists (HKDF-SHA256,
/// `info` = [`GROUP_INFO`] followed by the address).
pub fn group_key(lists: &SigningKey, url: &str) -> Result<SigningKey> {
    let hk = hkdf::Hkdf::<Sha256>::new(None, &lists.to_bytes());
    let mut okm = [0u8; 32];
    let info = format!("{GROUP_INFO}{url}");
    hk.expand(info.as_bytes(), &mut okm)
        .map_err(|_| anyhow::anyhow!("HKDF: 32 bytes always fit"))?;
    SigningKey::from_bytes(&okm).context("key of the measurement group")
}

/// The id of the measurement group signed by `key`: 24 hex characters, like the groups
/// of B2.
pub fn group_id(key: &SigningKey) -> String {
    hex_encode(&Sha256::digest(key.verifying_key().to_bytes())[..12])
}

/// Leading zero bits of an event id (NIP-13).
fn zero_bits(id: &str) -> u32 {
    let mut n = 0;
    for c in id.chars() {
        let v = c.to_digit(16).unwrap_or(0);
        if v == 0 {
            n += 4;
        } else {
            return n + v.leading_zeros() - 28;
        }
    }
    n
}

/// A signed event with `bits` of proof of work (NIP-13); without one when `bits` is 0.
fn mined(
    key: &SigningKey,
    created_at: i64,
    kind: u32,
    tags: Vec<Vec<String>>,
    content: String,
    bits: u32,
) -> Event {
    if bits == 0 {
        return Event::signed(key, created_at, kind, tags, content);
    }
    let pubkey = public_hex(key);
    let target = bits.to_string();
    let mut nonce: u64 = 0;
    loop {
        let mut t = tags.clone();
        t.push(vec!["nonce".into(), nonce.to_string(), target.clone()]);
        let e = Event::new_unsigned(&pubkey, created_at, kind, t.clone(), content.clone());
        if zero_bits(&e.id) >= bits {
            return Event::signed(key, created_at, kind, t, content);
        }
        nonce += 1;
    }
}

/// The difficulty in a refusal `pow: ...` (the first number of the message).
fn asked_bits(message: &str) -> Option<u32> {
    if !message.starts_with("pow:") {
        return None;
    }
    message
        .split(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())
        .and_then(|s| s.parse().ok())
}

/// Sends one event, with the relay's proof of work; once more with the difficulty of a
/// refusal `pow:`. Returns the answer and the event.
#[allow(clippy::too_many_arguments)]
async fn send<N: Network>(
    net: &N,
    url: &str,
    key: &SigningKey,
    created_at: i64,
    kind: u32,
    tags: Vec<Vec<String>>,
    content: String,
    pow: u32,
) -> Option<(Written, Event)> {
    let mut bits = pow;
    for _ in 0..2 {
        if bits > MAX_POW {
            return None;
        }
        let (k, t, c) = (key.clone(), tags.clone(), content.clone());
        let e = tokio::task::spawn_blocking(move || mined(&k, created_at, kind, t, c, bits))
            .await
            .ok()?;
        match net.write(url, e.clone(), key.clone()).await {
            Written::Refused(m) => match asked_bits(&m) {
                Some(b) if b > bits => bits = b,
                _ => return Some((Written::Refused(m), e)),
            },
            w => return Some((w, e)),
        }
    }
    None
}

/// NIP-44 version 2: `plaintext` encrypted from `key` to the public key `to` (x only,
/// 32 bytes), with `nonce`.
pub fn nip44_encrypt(
    key: &SigningKey,
    to: &[u8],
    plaintext: &str,
    nonce: [u8; 32],
) -> Result<String> {
    use base64::Engine as _;
    use chacha20::cipher::{KeyIvInit, StreamCipher};
    use hmac::Mac;
    let mut sec1 = vec![0x02];
    sec1.extend_from_slice(to);
    let public = k256::PublicKey::from_sec1_bytes(&sec1).context("NIP-44: public key")?;
    let secret = k256::SecretKey::from_slice(&key.to_bytes()).context("NIP-44: key")?;
    let shared = k256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine());
    let (conversation, _) =
        hkdf::Hkdf::<Sha256>::extract(Some(b"nip44-v2"), shared.raw_secret_bytes());
    let hk = hkdf::Hkdf::<Sha256>::from_prk(&conversation)
        .map_err(|_| anyhow::anyhow!("NIP-44: conversation key"))?;
    let mut keys = [0u8; 76];
    hk.expand(&nonce, &mut keys)
        .map_err(|_| anyhow::anyhow!("NIP-44: message keys"))?;
    let len = plaintext.len();
    anyhow::ensure!((1..=65535).contains(&len), "NIP-44: 1 to 65535 bytes");
    let mut buf = Vec::with_capacity(2 + padded_len(len));
    buf.extend_from_slice(&(len as u16).to_be_bytes());
    buf.extend_from_slice(plaintext.as_bytes());
    buf.resize(2 + padded_len(len), 0);
    let mut cipher = chacha20::ChaCha20::new_from_slices(&keys[..32], &keys[32..44])
        .map_err(|_| anyhow::anyhow!("NIP-44: ChaCha20 key"))?;
    cipher.apply_keystream(&mut buf);
    let mut mac = hmac::Hmac::<Sha256>::new_from_slice(&keys[44..])
        .map_err(|_| anyhow::anyhow!("NIP-44: HMAC key"))?;
    mac.update(&nonce);
    mac.update(&buf);
    let mut payload = vec![2u8];
    payload.extend_from_slice(&nonce);
    payload.extend_from_slice(&buf);
    payload.extend_from_slice(&mac.finalize().into_bytes());
    Ok(base64::engine::general_purpose::STANDARD.encode(payload))
}

fn padded_len(len: usize) -> usize {
    if len <= 32 {
        return 32;
    }
    let next = 1usize << (usize::BITS - (len - 1).leading_zeros());
    let chunk = if next <= 256 { 32 } else { next / 8 };
    chunk * ((len - 1) / chunk + 1)
}

/// What one relay's measure needs besides the network and the clock.
pub struct Measure {
    /// The key of the lists, for the measurement groups; none: `nip29` is not measured.
    pub lists_key: Option<SigningKey>,
    /// End of the measure in this run (Unix seconds).
    pub deadline: i64,
}

/// Writes the witnesses of one class; `None` when the class is not measured.
async fn write_class<N: Network>(
    net: &N,
    target: &Target,
    state: &mut RelayState,
    ctx: &Measure,
    class: Class,
    key: &SigningKey,
    now: i64,
) -> Option<Witness> {
    let url = target.url.as_str();
    let me = public_hex(key);
    let witness = |kind: u32, e: &Event, secret: Option<String>, group: Option<String>| Witness {
        class,
        kind,
        id: e.id.clone(),
        author: e.pubkey.clone(),
        secret,
        group,
        created_at: now,
        next: 0,
        value: None,
        done: false,
        refused: false,
        last_skipped: false,
    };
    let secret = Some(hex_encode(&key.to_bytes()));
    match class {
        Class::Ephemeral => {
            for (kind, tags) in [
                (KIND_WITNESS, vec![]),
                (
                    KIND_PRESENCE,
                    vec![vec!["g".to_owned(), PRESENCE_CELL.to_owned()]],
                ),
            ] {
                match send(net, url, key, now, kind, tags, String::new(), target.pow).await {
                    Some((Written::Accepted, e)) => {
                        return Some(witness(kind, &e, secret.clone(), None))
                    }
                    Some((Written::Unreachable, _)) => return None,
                    _ => {}
                }
            }
            Some(Witness::refused(class, now))
        }
        Class::GiftWrap => {
            let mut nonce = [0u8; 32];
            rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut nonce);
            let to = hex_decode(&me)?;
            let content = nip44_encrypt(key, &to, "{}", nonce).ok()?;
            let tags = vec![vec!["p".to_owned(), me.clone()]];
            match send(
                net,
                url,
                key,
                now,
                KIND_GIFT_WRAP,
                tags,
                content,
                target.pow,
            )
            .await
            {
                Some((Written::Accepted, e)) => Some(witness(KIND_GIFT_WRAP, &e, secret, None)),
                Some((Written::Unreachable, _)) => None,
                _ => Some(Witness::refused(class, now)),
            }
        }
        Class::Nip29 => {
            let lists = ctx.lists_key.as_ref()?;
            let gkey = group_key(lists, url).ok()?;
            let id = group_id(&gkey);
            if !state.group_created {
                let h = |v: &str| vec![v.to_owned()];
                let tags = vec![
                    vec!["h".to_owned(), id.clone()],
                    vec!["name".to_owned(), id.clone()],
                    h("private"),
                    h("closed"),
                    h("restricted"),
                    h("hidden"),
                ];
                match send(
                    net,
                    url,
                    &gkey,
                    now,
                    KIND_CREATE_GROUP,
                    tags,
                    String::new(),
                    target.pow,
                )
                .await
                {
                    Some((Written::Accepted, _)) => state.group_created = true,
                    Some((Written::Refused(m), _))
                        if m.starts_with("duplicate") || m.contains("already exists") =>
                    {
                        state.group_created = true
                    }
                    Some((Written::Unreachable, _)) => return None,
                    _ => return Some(Witness::refused(class, now)),
                }
            }
            let tags = vec![vec!["h".to_owned(), id.clone()]];
            match send(
                net,
                url,
                &gkey,
                now,
                KIND_GROUP_MESSAGE,
                tags,
                String::new(),
                target.pow,
            )
            .await
            {
                Some((Written::Accepted, e)) => {
                    Some(witness(KIND_GROUP_MESSAGE, &e, None, Some(id)))
                }
                Some((Written::Unreachable, _)) => None,
                _ => Some(Witness::refused(class, now)),
            }
        }
    }
}

/// The key that answers AUTH for a witness.
fn reading_key(w: &Witness, url: &str, ctx: &Measure) -> Option<SigningKey> {
    match &w.secret {
        Some(s) => key_from_hex(s),
        None => group_key(ctx.lists_key.as_ref()?, url).ok(),
    }
}

/// What `measure_relay` gives after each change of its state: the witnesses written, then
/// each point read. The caller saves it, so a run that stops loses nothing.
pub type Progress<'a> = &'a (dyn Fn(&RelayState) + Send + Sync);

/// The measure of one relay in this run: the witnesses of this scan, then every point
/// due until the end of the run.
pub async fn measure_relay<N: Network, C: Clock>(
    net: &N,
    clock: &C,
    target: &Target,
    mut state: RelayState,
    ctx: &Measure,
    progress: Progress<'_>,
) -> RelayState {
    let url = target.url.as_str();
    if target.write {
        // One `created_at` for every witness of the scan: their points fall at the same
        // times, and share the requests.
        let now = clock.now();
        let key = new_key();
        let mut answered = false;
        for &class in &target.classes {
            if let Some(w) = write_class(net, target, &mut state, ctx, class, &key, now).await {
                state.witnesses.push(w);
                answered = true;
            }
        }
        // A relay not reached keeps its values, and is tried again at the next run.
        if answered {
            state.last_write = Some(now);
            progress(&state);
        }
    }
    let mut last_req = i64::MIN / 2;
    let mut asked_this_run: Option<bool> = None;
    loop {
        let Some(due) = state.witnesses.iter().filter_map(Witness::due_at).min() else {
            break;
        };
        let at = due.max(last_req + MIN_GAP);
        if at > ctx.deadline {
            break;
        }
        clock.sleep_until(at).await;
        let now = clock.now();
        // The witnesses due now that share the key of the first one: one request.
        let due: Vec<(usize, usize)> = state
            .witnesses
            .iter()
            .enumerate()
            .filter_map(|(i, w)| w.point_at(now).map(|p| (i, p)))
            .collect();
        let Some(&(first, _)) = due.first() else {
            continue;
        };
        let Some(key) = reading_key(&state.witnesses[first], url, ctx) else {
            // No key any more (the key of the lists is gone): the witness is dropped.
            state.witnesses[first].refuse();
            continue;
        };
        let author = public_hex(&key);
        let batch: Vec<(usize, usize)> = due
            .into_iter()
            .filter(|&(i, _)| {
                reading_key(&state.witnesses[i], url, ctx).is_some_and(|k| public_hex(&k) == author)
            })
            .collect();
        let filters = batch
            .iter()
            .map(|&(i, _)| state.witnesses[i].filter())
            .collect();
        last_req = now;
        let r = net.read(url, filters, key).await;
        asked_this_run = Some(asked_this_run.unwrap_or(false) || r.auth_asked);
        for (i, p) in batch {
            let w = &mut state.witnesses[i];
            if r.refused && r.auth_asked {
                w.refuse();
            } else if r.refused || !r.answered {
                w.skip(p);
            } else {
                w.record(p, r.found.contains(&w.id));
            }
        }
        if r.answered || r.refused {
            state.measured_at = Some(now);
        }
        progress(&state);
    }
    if let Some(asked) = asked_this_run {
        state.auth_read = asked;
    }
    state.prune();
    state
}

/// The measure of every target, at the same time. `save` receives the whole store after
/// each change of a relay: the witnesses are kept from the moment they are written.
pub async fn run<N: Network, C: Clock>(
    mut store: Store,
    targets: Vec<Target>,
    net: Arc<N>,
    clock: Arc<C>,
    ctx: Arc<Measure>,
    save: impl Fn(&Store),
) -> Store {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, RelayState)>();
    let mut tasks = tokio::task::JoinSet::new();
    for t in targets {
        // The store keeps the state of the relay while it is measured: a save at any time
        // holds every relay.
        let state = store.relays.get(&t.url).cloned().unwrap_or_default();
        let (net, clock, ctx, tx) = (net.clone(), clock.clone(), ctx.clone(), tx.clone());
        tasks.spawn(async move {
            let url = t.url.clone();
            let progress = move |s: &RelayState| {
                let _ = tx.send((url.clone(), s.clone()));
            };
            let s = measure_relay(net.as_ref(), clock.as_ref(), &t, state, &ctx, &progress).await;
            (t.url, s)
        });
    }
    drop(tx);
    // A relay whose measure ended: a change sent before its end is older than its result.
    let mut ended = BTreeSet::new();
    loop {
        tokio::select! {
            // The changes first: those of a relay are all sent before its measure ends.
            biased;
            Some((url, s)) = rx.recv() => {
                if !ended.contains(&url) {
                    store.relays.insert(url, s);
                    save(&store);
                }
            }
            done = tasks.join_next() => match done {
                None => break,
                Some(Ok((url, s))) => {
                    store.relays.insert(url.clone(), s);
                    ended.insert(url);
                    save(&store);
                }
                Some(Err(e)) => eprintln!("retention: a measure stopped: {e}"),
            },
        }
    }
    store
}

/// One relay in `retention.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelayReport {
    pub url: String,
    pub measured_at: String,
    pub auth_read: bool,
    pub keep: BTreeMap<String, u64>,
}

/// `retention.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub schema: u32,
    pub generated_at: String,
    pub relays: Vec<RelayReport>,
}

fn rfc3339(t: i64) -> String {
    use time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::from_unix_timestamp(t)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
        .format(&Rfc3339)
        .unwrap_or_default()
}

impl Report {
    /// The file for `store`: the relays with a point read, in address order, the values
    /// as they are. `generated_at` stays that of `previous` while nothing else changed,
    /// so that an unchanged run writes the same bytes.
    pub fn of(store: &Store, previous: Option<&str>, now: &str) -> Report {
        let relays = store
            .relays
            .iter()
            .filter(|(_, s)| !s.catalogue_only)
            .filter_map(|(url, s)| {
                Some(RelayReport {
                    url: url.clone(),
                    measured_at: rfc3339(s.measured_at?),
                    auth_read: s.auth_read,
                    keep: [Class::Ephemeral, Class::GiftWrap, Class::Nip29]
                        .into_iter()
                        .filter_map(|c| s.keep(c).map(|v| (c.key().to_owned(), v)))
                        .collect(),
                })
            })
            .collect();
        let previous: Option<Report> = previous.and_then(|t| serde_json::from_str(t).ok());
        let generated_at = match previous {
            Some(p) if p.relays == relays && p.schema == SCHEMA => p.generated_at,
            _ => now.to_owned(),
        };
        Report {
            schema: SCHEMA,
            generated_at,
            relays,
        }
    }

    /// Pretty JSON with a final newline.
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a report serialises");
        s.push('\n');
        s
    }
}

/// The relays, through Tor.
pub struct Relays {
    pub tor: Arc<dyn Connector>,
}

/// The connection's name (its isolation through Tor).
const CELL: &str = "retention";

impl Network for Relays {
    async fn write(&self, url: &str, event: Event, key: SigningKey) -> Written {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let handle = relay::spawn(
            url.to_owned(),
            CELL.to_owned(),
            Vec::new(),
            self.tor.clone(),
            tx,
            Some(key),
        );
        let id = event.id.clone();
        handle.publish(event);
        let mut until = tokio::time::Instant::now() + CONNECT;
        let mut connected = false;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(until) => {
                    return if connected { Written::NoAnswer } else { Written::Unreachable };
                }
                ev = rx.recv() => match ev {
                    Some(RelayEvent::State { state: ConnState::Connected, .. }) => {
                        connected = true;
                        until = tokio::time::Instant::now() + ANSWER;
                    }
                    Some(RelayEvent::State { state: ConnState::Abandoned { reason }, .. }) => {
                        return if connected { Written::Refused(reason) } else { Written::Unreachable };
                    }
                    Some(RelayEvent::Ok { id: got, accepted, message, .. }) if got == id => {
                        return if accepted { Written::Accepted } else { Written::Refused(message) };
                    }
                    Some(_) => {}
                    None => return Written::Unreachable,
                },
            }
        }
    }

    async fn read(&self, url: &str, filters: Vec<Filter>, key: SigningKey) -> Read {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let wanted = filters.clone();
        let _handle = relay::spawn(
            url.to_owned(),
            CELL.to_owned(),
            filters,
            self.tor.clone(),
            tx,
            Some(key),
        );
        let mut out = Read::default();
        let mut until = tokio::time::Instant::now() + CONNECT;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(until) => return out,
                ev = rx.recv() => match ev {
                    Some(RelayEvent::State { state: ConnState::Connected, .. }) => {
                        until = tokio::time::Instant::now() + READ;
                    }
                    Some(RelayEvent::State { state: ConnState::Abandoned { reason }, .. }) => {
                        out.refused = out.auth_asked || reason.starts_with("auth");
                        out.auth_asked |= reason.starts_with("auth");
                        return out;
                    }
                    Some(RelayEvent::Event { event, .. }) => {
                        if wanted.iter().any(|f| f.matches(&event)) {
                            out.found.insert(event.id);
                        }
                    }
                    Some(RelayEvent::Eose { .. }) => {
                        out.answered = true;
                        return out;
                    }
                    Some(RelayEvent::Closed { reason, .. }) => {
                        if reason.starts_with("auth-required:") && !out.auth_asked {
                            // The connection answers AUTH, then asks again.
                            out.auth_asked = true;
                        } else {
                            out.refused = true;
                            return out;
                        }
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
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::Mutex;

    /// A clock that jumps to the time asked for.
    struct FakeClock(AtomicI64);

    impl Clock for FakeClock {
        fn now(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
        async fn sleep_until(&self, t: i64) {
            self.0.fetch_max(t, Ordering::SeqCst);
        }
    }

    /// How the simulated relay behaves.
    #[derive(Default, Clone)]
    struct Behaviour {
        /// Kinds refused at writing.
        refuse: Vec<u32>,
        /// Accepted but never stored.
        drop_all: bool,
        /// Kept this many seconds, by kind; absent: kept for ever.
        keep: BTreeMap<u32, i64>,
        /// Asks for AUTH to read.
        auth: bool,
        /// Refuses the reading after AUTH.
        refuse_read: bool,
        /// Proof of work asked for (refusal `pow:` below it).
        pow: u32,
        /// Not reached.
        down: bool,
    }

    /// A relay in memory, on the fake clock.
    struct FakeRelay {
        clock: Arc<FakeClock>,
        how: Behaviour,
        events: Mutex<Vec<Event>>,
        requests: Mutex<Vec<i64>>,
    }

    impl Network for Arc<FakeRelay> {
        async fn write(&self, _url: &str, event: Event, _key: SigningKey) -> Written {
            assert!(event.verify().is_ok());
            if self.how.down {
                return Written::Unreachable;
            }
            if self.how.refuse.contains(&event.kind) {
                return Written::Refused("blocked: kind".into());
            }
            if zero_bits(&event.id) < self.how.pow {
                return Written::Refused(format!("pow: difficulty {} required", self.how.pow));
            }
            if !self.how.drop_all {
                self.events.lock().unwrap().push(event);
            }
            Written::Accepted
        }

        async fn read(&self, _url: &str, filters: Vec<Filter>, _key: SigningKey) -> Read {
            let now = self.clock.now();
            self.requests.lock().unwrap().push(now);
            if self.how.auth && self.how.refuse_read {
                return Read {
                    auth_asked: true,
                    refused: true,
                    ..Read::default()
                };
            }
            let found = self
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| filters.iter().any(|f| f.matches(e)))
                .filter(|e| {
                    self.how
                        .keep
                        .get(&e.kind)
                        .is_none_or(|k| now - e.created_at < *k)
                })
                .map(|e| e.id.clone())
                .collect();
            Read {
                found,
                answered: true,
                auth_asked: self.how.auth,
                refused: false,
            }
        }
    }

    const START: i64 = 1_800_000_000;
    /// Time from the start of a run to the witnesses (the scan of A6 before).
    const WRITE_DELAY: i64 = 5 * MINUTE;

    fn relay(how: Behaviour) -> (Arc<FakeRelay>, Arc<FakeClock>) {
        let clock = Arc::new(FakeClock(AtomicI64::new(START)));
        let r = Arc::new(FakeRelay {
            clock: clock.clone(),
            how,
            events: Mutex::new(Vec::new()),
            requests: Mutex::new(Vec::new()),
        });
        (r, clock)
    }

    fn target(classes: &[Class], write: bool) -> Target {
        Target {
            url: "wss://relay.example".into(),
            classes: classes.iter().copied().collect(),
            write,
            pow: 0,
        }
    }

    /// One run of the scan at `clock`'s time, the measure until its limit.
    async fn one_run(
        r: &Arc<FakeRelay>,
        clock: &Arc<FakeClock>,
        t: &Target,
        state: RelayState,
        lists_key: Option<SigningKey>,
    ) -> RelayState {
        let ctx = Measure {
            lists_key,
            deadline: clock.now() + RUN_LIMIT,
        };
        measure_relay(r, clock.as_ref(), t, state, &ctx, &|_| {}).await
    }

    /// Runs one a day from `START` (the first one writes), `days` runs in all.
    async fn days(
        how: Behaviour,
        classes: &[Class],
        days: i64,
        lists_key: Option<SigningKey>,
    ) -> (RelayState, Arc<FakeRelay>) {
        let (r, clock) = relay(how);
        let mut state = RelayState::default();
        for d in 0..days {
            // The scan writes a few minutes after the start of the run.
            let start = START + d * DAY;
            let at = if d == 0 { start + WRITE_DELAY } else { start };
            clock.0.store(at, Ordering::SeqCst);
            let t = target(classes, d == 0);
            state = one_run(&r, &clock, &t, state, lists_key.clone()).await;
        }
        (state, r)
    }

    /// Criterion 1: a relay that deletes an ephemeral event after 300 s gives 240.
    #[tokio::test]
    async fn deleted_after_300_s_gives_240() {
        let how = Behaviour {
            keep: [(KIND_WITNESS, 300)].into(),
            ..Behaviour::default()
        };
        let (s, _) = days(how, &[Class::Ephemeral], 1, None).await;
        assert_eq!(s.keep(Class::Ephemeral), Some(240));
        assert!(s.witnesses.iter().all(|w| w.done));
    }

    /// A run saves the store from the write of the witnesses, then at each point read: a
    /// run that stops before its end keeps its witnesses. The last save is the result.
    #[tokio::test]
    async fn the_store_is_saved_from_the_write() {
        let how = Behaviour {
            keep: [(KIND_WITNESS, 300)].into(),
            ..Behaviour::default()
        };
        let (r, clock) = relay(how);
        clock.0.store(START + WRITE_DELAY, Ordering::SeqCst);
        let ctx = Measure {
            lists_key: None,
            deadline: clock.now() + RUN_LIMIT,
        };
        let other = RelayState {
            last_write: Some(1),
            ..RelayState::default()
        };
        let mut store = Store::default();
        store
            .relays
            .insert("wss://other.example".into(), other.clone());
        let saves = Mutex::new(Vec::<Store>::new());
        let end = run(
            store,
            vec![target(&[Class::Ephemeral], true)],
            Arc::new(r),
            clock,
            Arc::new(ctx),
            |s| saves.lock().unwrap().push(s.clone()),
        )
        .await;
        let saves = saves.into_inner().unwrap();
        assert!(saves.len() >= 3, "{}", saves.len());
        // The first save: the witness is written, no point is read yet.
        let first = &saves[0].relays["wss://relay.example"];
        assert_eq!(first.witnesses.len(), 1);
        assert!(!first.witnesses[0].done);
        assert!(first.last_write.is_some());
        // Every save holds every relay.
        assert!(saves
            .iter()
            .all(|s| s.relays["wss://other.example"] == other));
        assert_eq!(saves.last(), Some(&end));
        assert_eq!(
            end.relays["wss://relay.example"].keep(Class::Ephemeral),
            Some(240)
        );
    }

    /// Criterion 2: `OK true` without storing gives 0.
    #[tokio::test]
    async fn accepted_but_not_stored_gives_0() {
        let how = Behaviour {
            drop_all: true,
            ..Behaviour::default()
        };
        let (s, _) = days(how, &[Class::Ephemeral], 1, None).await;
        assert_eq!(s.keep(Class::Ephemeral), Some(0));
    }

    /// Criterion 3: a relay that refuses kind 29420 is measured with P.
    #[tokio::test]
    async fn refused_witness_uses_the_presence() {
        let how = Behaviour {
            refuse: vec![KIND_WITNESS],
            keep: [(KIND_PRESENCE, 300)].into(),
            ..Behaviour::default()
        };
        let (s, r) = days(how, &[Class::Ephemeral], 1, None).await;
        assert_eq!(s.keep(Class::Ephemeral), Some(240));
        let events = r.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, KIND_PRESENCE);
        assert_eq!(events[0].tag_value("g"), Some(PRESENCE_CELL));
        assert!(events[0].content.is_empty());
    }

    /// T and P refused: no value.
    #[tokio::test]
    async fn every_witness_refused_gives_no_value() {
        let how = Behaviour {
            refuse: vec![KIND_WITNESS, KIND_PRESENCE],
            ..Behaviour::default()
        };
        let (s, _) = days(how, &[Class::Ephemeral], 1, None).await;
        assert_eq!(s.keep(Class::Ephemeral), None);
    }

    /// A relay not reached: no witness, no value, tried again at the next run.
    #[tokio::test]
    async fn unreachable_relay_keeps_its_values() {
        let how = Behaviour {
            down: true,
            ..Behaviour::default()
        };
        let (s, _) = days(how, &[Class::Ephemeral, Class::GiftWrap], 1, None).await;
        assert!(s.witnesses.is_empty());
        assert_eq!(s.last_write, None);
    }

    /// Criterion 4: a relay that asks for AUTH: `auth_read` and a value.
    #[tokio::test]
    async fn auth_to_read() {
        let how = Behaviour {
            auth: true,
            keep: [(KIND_WITNESS, 300)].into(),
            ..Behaviour::default()
        };
        let (s, _) = days(how, &[Class::Ephemeral], 1, None).await;
        assert!(s.auth_read);
        assert_eq!(s.keep(Class::Ephemeral), Some(240));
        // A reading refused after AUTH: no value.
        let how = Behaviour {
            auth: true,
            refuse_read: true,
            ..Behaviour::default()
        };
        let (s, _) = days(how, &[Class::Ephemeral], 1, None).await;
        assert!(s.auth_read);
        assert_eq!(s.keep(Class::Ephemeral), None);
    }

    /// Criterion 5: kind 1059 kept 3 days gives 172800 after the point of 4 days.
    #[tokio::test]
    async fn gift_wrap_kept_3_days() {
        let how = Behaviour {
            keep: [(KIND_GIFT_WRAP, 3 * DAY)].into(),
            ..Behaviour::default()
        };
        let (s, r) = days(how.clone(), &[Class::GiftWrap], 4, None).await;
        // After the runs of days 0 to 3: points 1 h, 1 d, 2 d read; 4 d not yet.
        assert_eq!(s.keep(Class::GiftWrap), Some(2 * DAY as u64));
        assert!(!s.witnesses[0].done);
        drop(r);
        let (s, r) = days(how, &[Class::GiftWrap], 5, None).await;
        assert_eq!(s.keep(Class::GiftWrap), Some(172_800));
        assert!(s.witnesses[0].done);
        // The witness: kind 1059, `p` = its author, content encrypted (NIP-44 v2).
        let e = &r.events.lock().unwrap()[0];
        assert_eq!(e.kind, KIND_GIFT_WRAP);
        assert_eq!(e.tag_value("p"), Some(e.pubkey.as_str()));
        use base64::Engine as _;
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&e.content)
            .unwrap();
        assert_eq!(raw[0], 2, "NIP-44 version 2");
        assert_eq!(raw.len(), 1 + 32 + 2 + 32 + 32);
    }

    /// The points of a run share their requests, 30 s apart at least, 20 at most a week.
    #[tokio::test]
    async fn requests_of_a_week() {
        let (s, r) = days(
            Behaviour::default(),
            &[Class::Ephemeral, Class::GiftWrap],
            8,
            None,
        )
        .await;
        let req = r.requests.lock().unwrap();
        assert!(req.windows(2).all(|w| w[1] - w[0] >= MIN_GAP));
        assert!(req.len() <= 20, "{} requests", req.len());
        assert_eq!(r.events.lock().unwrap().len(), 2, "2 writes a week");
        assert_eq!(s.keep(Class::Ephemeral), Some(7 * DAY as u64));
        assert_eq!(s.keep(Class::GiftWrap), Some(7 * DAY as u64));
    }

    /// The measurement group is created once, with the key derived from the key of the
    /// lists, then reused.
    #[tokio::test]
    async fn measurement_group() {
        let lists = new_key();
        let (r, clock) = relay(Behaviour::default());
        let t = target(&[Class::Nip29], true);
        let s = one_run(&r, &clock, &t, RelayState::default(), Some(lists.clone())).await;
        assert!(s.group_created);
        assert_eq!(s.keep(Class::Nip29), Some(HOUR as u64));
        clock.0.store(START + 7 * DAY, Ordering::SeqCst);
        let s = one_run(&r, &clock, &t, s, Some(lists.clone())).await;
        let events = r.events.lock().unwrap().clone();
        let gkey = group_key(&lists, &t.url).unwrap();
        let kinds: Vec<u32> = events.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [KIND_CREATE_GROUP, KIND_GROUP_MESSAGE, KIND_GROUP_MESSAGE]
        );
        assert!(events.iter().all(|e| e.pubkey == public_hex(&gkey)));
        assert!(events
            .iter()
            .all(|e| e.tag_value("h") == Some(group_id(&gkey).as_str())));
        assert!(events[0]
            .tags
            .iter()
            .any(|t| t == &vec!["hidden".to_owned()]));
        assert!(events[0]
            .tags
            .iter()
            .any(|t| t == &vec!["closed".to_owned()]));
        // The key of the group is never in the state.
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains(&hex_encode(&gkey.to_bytes())));
        // Without the key of the lists, `nip29` is not measured.
        let (r, clock) = relay(Behaviour::default());
        let s = one_run(&r, &clock, &t, RelayState::default(), None).await;
        assert_eq!(s.keep(Class::Nip29), None);
        assert!(r.events.lock().unwrap().is_empty());
    }

    /// The proof of work asked for in a refusal `pow:` is computed, once.
    #[tokio::test]
    async fn proof_of_work() {
        let how = Behaviour {
            pow: 8,
            ..Behaviour::default()
        };
        let (s, r) = days(how, &[Class::Ephemeral], 1, None).await;
        assert_eq!(s.keep(Class::Ephemeral), Some(HOUR as u64));
        let e = &r.events.lock().unwrap()[0];
        assert!(zero_bits(&e.id) >= 8);
        assert_eq!(e.kind, KIND_WITNESS);
    }

    /// Overlapping witnesses: the newest finished one gives the value; a newer one
    /// replaces it as soon as it proves more.
    #[test]
    fn value_of_overlapping_witnesses() {
        let w = |created_at, value, done| Witness {
            value,
            done,
            created_at,
            ..Witness::refused(Class::GiftWrap, 0)
        };
        let mut old = w(0, Some(30 * DAY as u64), true);
        old.refused = false;
        let mut newer = w(7 * DAY, Some(DAY as u64), false);
        newer.refused = false;
        let mut s = RelayState {
            witnesses: vec![old, newer],
            ..RelayState::default()
        };
        assert_eq!(s.keep(Class::GiftWrap), Some(30 * DAY as u64));
        s.witnesses[1].value = Some(60 * DAY as u64);
        assert_eq!(s.keep(Class::GiftWrap), Some(60 * DAY as u64));
        // The newer one finds an absent point: its value is used.
        s.witnesses[1].value = Some(2 * DAY as u64);
        s.witnesses[1].done = true;
        assert_eq!(s.keep(Class::GiftWrap), Some(2 * DAY as u64));
        s.prune();
        assert_eq!(s.witnesses.len(), 1);
    }

    /// A point missed (relay not reached) is passed over; the next one happens.
    #[test]
    fn missed_points() {
        let mut w = Witness {
            kind: KIND_WITNESS,
            done: false,
            refused: false,
            ..Witness::refused(Class::Ephemeral, START)
        };
        assert_eq!(w.point_at(START + 29), None);
        assert_eq!(w.point_at(START + 30), Some(0));
        w.skip(0);
        // Three days later: the point of 1 day is passed over, not the one of 7 days.
        assert_eq!(w.point_at(START + 3 * DAY), Some(8));
        assert_eq!(w.point_at(START + 7 * DAY - 1), Some(8));
        assert_eq!(w.point_at(START + 7 * DAY), Some(9));
        w.record(8, true);
        assert_eq!(w.value, Some(DAY as u64));
        w.record(9, false);
        assert!(w.done);
        assert_eq!(w.value, Some(DAY as u64));
    }

    /// A last point passed over does not lower the value: the witness counts as one in
    /// progress.
    #[test]
    fn last_point_skipped_keeps_the_value() {
        let finished = Witness {
            value: Some(60 * DAY as u64),
            refused: false,
            ..Witness::refused(Class::GiftWrap, START)
        };
        let mut newer = Witness {
            kind: KIND_GIFT_WRAP,
            value: Some(30 * DAY as u64),
            next: 7,
            done: false,
            refused: false,
            ..Witness::refused(Class::GiftWrap, START + 7 * DAY)
        };
        newer.skip(7);
        assert!(newer.done && !newer.finished());
        let mut s = RelayState {
            witnesses: vec![finished, newer.clone()],
            ..RelayState::default()
        };
        assert_eq!(s.keep(Class::GiftWrap), Some(60 * DAY as u64));
        s.prune();
        assert_eq!(s.witnesses.len(), 2);
        // Every point passed over: the class keeps its value.
        let mut all = newer;
        all.value = None;
        s.witnesses[1] = all;
        assert_eq!(s.keep(Class::GiftWrap), Some(60 * DAY as u64));
        // Alone, it gives the value it proved.
        s.witnesses.remove(0);
        s.witnesses[0].value = Some(DAY as u64);
        assert_eq!(s.keep(Class::GiftWrap), Some(DAY as u64));
    }

    /// The state file is readable by this account only (it holds the measure keys).
    #[test]
    fn state_file_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let d = tempfile::tempdir().unwrap();
        Store::default().save(d.path()).unwrap();
        let mode = std::fs::metadata(d.path().join(STATE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    /// Criterion 7: two runs without change write the same file.
    #[test]
    fn same_file_without_change() {
        let mut store = Store::default();
        let mut s = RelayState {
            measured_at: Some(START),
            ..RelayState::default()
        };
        s.witnesses.push(Witness {
            value: Some(240),
            refused: false,
            ..Witness::refused(Class::Ephemeral, START)
        });
        store.relays.insert("wss://b.example".into(), s);
        store
            .relays
            .insert("wss://a.example".into(), RelayState::default());
        let first = Report::of(&store, None, "2026-12-28T09:00:00Z").to_json();
        let second = Report::of(&store, Some(&first), "2026-12-29T09:00:00Z").to_json();
        assert_eq!(first, second);
        let r: Report = serde_json::from_str(&first).unwrap();
        assert_eq!(r.relays.len(), 1, "a relay without a point read is absent");
        assert_eq!(r.relays[0].keep.get("ephemeral"), Some(&240));
        assert!(first.contains("\"measured_at\": \"2027-01-15T08:00:00Z\""));
    }

    /// The plan: relays of the geohash lists when the scan checks them, the recommended
    /// ones once in `rotation_days`, the others leave.
    #[test]
    fn plan_of_a_run() {
        let geohash: BTreeSet<String> = ["wss://a.example", "wss://b.example"]
            .map(String::from)
            .into();
        let checked: BTreeMap<String, u32> = [("wss://a.example".to_owned(), 12)].into();
        let recommended: BTreeMap<String, BTreeSet<Class>> = [(
            "wss://r.example".to_owned(),
            [Class::Nip29, Class::Ephemeral].into(),
        )]
        .into();
        let mut store = Store::default();
        store
            .relays
            .insert("wss://gone.example".into(), RelayState::default());
        let plan = Plan {
            geohash: &geohash,
            checked: &checked,
            recommended: &recommended,
            catalogue: &BTreeMap::new(),
            rotation_days: 7,
        };
        let t = plan.targets(&mut store, START);
        assert!(!store.relays.contains_key("wss://gone.example"));
        let urls: Vec<&str> = t.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["wss://a.example", "wss://r.example"]);
        assert_eq!(t[0].pow, 12);
        assert_eq!(t[0].classes, [Class::Ephemeral, Class::GiftWrap].into());
        store.relays.insert(
            "wss://r.example".into(),
            RelayState {
                last_write: Some(START - DAY),
                ..RelayState::default()
            },
        );
        let t = plan.targets(&mut store, START);
        assert_eq!(t.len(), 1, "written a day ago: not again");
    }

    /// A relay of the recommended lists that is also in the geohash lists is measured on
    /// its rotation, even when the scan does not test it in this run.
    #[test]
    fn recommended_relay_in_the_geohash_lists_follows_its_rotation() {
        let url = "wss://relay001.example".to_owned();
        let geohash: BTreeSet<String> = [url.clone()].into();
        let checked: BTreeMap<String, u32> = BTreeMap::new();
        let recommended: BTreeMap<String, BTreeSet<Class>> =
            [(url.clone(), [Class::Ephemeral, Class::Nip29].into())].into();
        let mut store = Store::default();
        let plan = Plan {
            geohash: &geohash,
            checked: &checked,
            recommended: &recommended,
            catalogue: &BTreeMap::new(),
            rotation_days: 7,
        };
        let t = plan.targets(&mut store, START);
        assert_eq!(t.len(), 1, "not tested by the scan: measured all the same");
        assert!(t[0].write);
        assert_eq!(t[0].pow, 0);
        assert_eq!(
            t[0].classes,
            [Class::Ephemeral, Class::GiftWrap, Class::Nip29].into()
        );
        store.relays.insert(
            url.clone(),
            RelayState {
                last_write: Some(START - DAY),
                ..RelayState::default()
            },
        );
        assert!(
            plan.targets(&mut store, START).is_empty(),
            "written a day ago, not tested: not again"
        );
        let checked: BTreeMap<String, u32> = [(url.clone(), 8)].into();
        let plan = Plan {
            checked: &checked,
            ..plan
        };
        let t = plan.targets(&mut store, START);
        assert!(t[0].write, "tested by the scan: written again");
        assert_eq!(t[0].pow, 8);
    }

    /// E61: a candidate of the catalogue is measured on its rotation, and stays out of
    /// `retention.json`; when a list names it, it goes in.
    #[test]
    fn catalogue_candidates_are_measured_but_not_published() {
        let url = "wss://c.example".to_owned();
        let none: BTreeSet<String> = BTreeSet::new();
        let checked: BTreeMap<String, u32> = BTreeMap::new();
        let catalogue: BTreeMap<String, BTreeSet<Class>> =
            [(url.clone(), [Class::GiftWrap].into())].into();
        let mut store = Store::default();
        let plan = Plan {
            geohash: &none,
            checked: &checked,
            recommended: &BTreeMap::new(),
            catalogue: &catalogue,
            rotation_days: 30,
        };
        let t = plan.targets(&mut store, START);
        assert_eq!(t.len(), 1);
        assert!(t[0].write);
        assert_eq!(t[0].classes, [Class::GiftWrap].into());
        let s = store.relays.get_mut(&url).unwrap();
        assert!(s.catalogue_only);
        s.measured_at = Some(START);
        assert!(Report::of(&store, None, "now").relays.is_empty());
        let recommended: BTreeMap<String, BTreeSet<Class>> =
            [(url.clone(), [Class::GiftWrap].into())].into();
        let plan = Plan {
            recommended: &recommended,
            ..plan
        };
        plan.targets(&mut store, START);
        assert_eq!(Report::of(&store, None, "now").relays.len(), 1);
    }

    /// The connections of a run, against a relay on the loopback address that asks for
    /// AUTH (NIP-42) to read: the witness is written, then found again after AUTH.
    #[tokio::test]
    async fn connections_with_auth() {
        use futures_util::{SinkExt, StreamExt};
        use serde_json::{json, Value};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let stored: Arc<Mutex<Vec<Value>>> = Arc::default();
        let kept = stored.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let stored = kept.clone();
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                    ws.send(Message::text(json!(["AUTH", "challenge"]).to_string()))
                        .await
                        .unwrap();
                    let mut authed = false;
                    while let Some(Ok(Message::Text(t))) = ws.next().await {
                        let m: Value = serde_json::from_str(&t).unwrap();
                        let answer = |v: Value| Message::text(v.to_string());
                        match m[0].as_str().unwrap() {
                            "EVENT" => {
                                stored.lock().unwrap().push(m[1].clone());
                                let id = m[1]["id"].clone();
                                ws.send(answer(json!(["OK", id, true, ""]))).await.unwrap();
                            }
                            "AUTH" => {
                                authed = true;
                                let id = m[1]["id"].clone();
                                ws.send(answer(json!(["OK", id, true, ""]))).await.unwrap();
                            }
                            "REQ" if !authed => {
                                let msg = json!(["CLOSED", m[1], "auth-required: read"]);
                                ws.send(answer(msg)).await.unwrap();
                            }
                            "REQ" => {
                                let events = stored.lock().unwrap().clone();
                                for e in events {
                                    let msg = json!(["EVENT", m[1], e]);
                                    ws.send(answer(msg)).await.unwrap();
                                }
                                ws.send(answer(json!(["EOSE", m[1]]))).await.unwrap();
                            }
                            _ => {}
                        }
                    }
                });
            }
        });
        let net = Relays {
            tor: Arc::new(geohash_relays_net::connector::Loopback),
        };
        let url = format!("ws://127.0.0.1:{port}");
        let key = new_key();
        let e = Event::signed(&key, 1_800_000_000, KIND_WITNESS, vec![], String::new());
        assert_eq!(
            net.write(&url, e.clone(), key.clone()).await,
            Written::Accepted
        );
        let w = Witness {
            kind: KIND_WITNESS,
            id: e.id.clone(),
            author: e.pubkey.clone(),
            done: false,
            refused: false,
            ..Witness::refused(Class::Ephemeral, 1_800_000_000)
        };
        let r = net.read(&url, vec![w.filter()], key).await;
        assert!(r.answered && r.auth_asked && !r.refused);
        assert_eq!(r.found, [e.id].into());
    }

    /// NIP-44 v2, vector of the NIP (sec1 = 1, sec2 = 2, nonce = 1, plaintext « a »).
    #[test]
    fn nip44_vector() {
        let mut one = [0u8; 32];
        one[31] = 1;
        let mut two = [0u8; 32];
        two[31] = 2;
        let k1 = SigningKey::from_bytes(&one).unwrap();
        let k2 = SigningKey::from_bytes(&two).unwrap();
        let got = nip44_encrypt(&k1, &k2.verifying_key().to_bytes(), "a", one).unwrap();
        assert_eq!(
            got,
            "AgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABee0G5VSK0/9YypIObAtDKfYEAjD35uVkHyB0F4DwrcNaCXlCWZKaArsGrY6M9wnuTMxWfp1RTN9Xga8no+kF5Vsb"
        );
        assert_eq!(padded_len(33), 64);
        assert_eq!(padded_len(257), 320);
    }
}
