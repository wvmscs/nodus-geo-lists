// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The lists the project recommends to every B2 node, signed with the key of the lists
//! (decision `docs/decisions/2026-11-29-recommended-lists.md` of nodus-retis):
//!
//! - each list of `[recommended]` becomes a NIP-51 relay set (kind 30002, `d` = the
//!   list's name, one `relay` tag per relay, in order);
//! - the Blossom servers become a BUD-03 server list (kind 10063, one `server` tag per
//!   server, best first);
//! - the proposed channels become a NIP-51 simple groups list (kind 10009, one `group`
//!   tag per channel, in order: group id, relay, `<server>#<channel>`, B2 link);
//! - the call servers become a « MoQ server list » of Nests (kind 10112, one `server` tag
//!   per server: MoQ router, then access service), in `call-servers.json`;
//! - the manifest of the geohash lists gets a NIP-94 description (kind 1063, `url` and
//!   `x` = its SHA-256), in `geohash.json`;
//! - an event is signed again only when its content changes: its date stays the date of
//!   the change, and the nodes ignore a list that is not newer than theirs;
//! - the events go in the publication repository (`[recommended] directory`) and on the
//!   relays of `[recommended] relays`, through Tor.
//!
//! The secret key comes from the environment (`B2_LISTS_SECRET`), or from the token file
//! next to the settings; never from the settings file.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use geohash_relays_net::connector::Connector;
use geohash_relays_net::nostr::Event;
use geohash_relays_net::relay::{self, RelayEvent};
use k256::schnorr::SigningKey;

use crate::config::Recommended;

/// NIP-51 « Relay sets ».
pub const KIND_RELAY_SET: u32 = 30002;
/// BUD-03 « User server list » (Blossom servers).
pub const KIND_BLOSSOM: u32 = 10063;
/// The list of the Blossom servers.
pub const BLOSSOM: &str = "blossom-servers";
/// NIP-94 « File metadata ».
pub const KIND_FILE_METADATA: u32 = 1063;
/// NIP-51 « Simple groups » (NIP-29 groups).
pub const KIND_SIMPLE_GROUPS: u32 = 10009;
/// The list of the channels proposed to the users.
pub const PROPOSED: &str = "proposed-channels";
/// « MoQ server list » of Nests: the call servers of the group calls.
pub const KIND_CALL_SERVERS: u32 = 10112;
/// The list of the call servers.
pub const CALL: &str = "call-servers";
/// The start of the link of a permanent server.
const SERVER_LINK: &str = "nodusretis://server?";
/// The file that signs the manifest of the geohash lists.
pub const GEOHASH_FILE: &str = "geohash.json";
/// The variable of the secret key (64 hex digits).
pub const SECRET: &str = "B2_LISTS_SECRET";
/// Time allowed to a relay to accept the events.
const RELAY_TIMEOUT: Duration = Duration::from_secs(90);

/// The lists of the settings: (name, relays). The names are the ones B2 nodes read.
pub fn lists(r: &Recommended) -> Vec<(&'static str, &[String])> {
    [
        ("b2-relays", r.b2_relays.as_slice()),
        ("dm-relays", r.dm_relays.as_slice()),
        ("server-relays", r.server_relays.as_slice()),
        ("inbox-relays", r.inbox_relays.as_slice()),
        ("directory-relays", r.directory_relays.as_slice()),
        (BLOSSOM, r.blossom_servers.as_slice()),
        (PROPOSED, r.proposed_channels.as_slice()),
    ]
    .into_iter()
    .filter(|(_, l)| !l.is_empty())
    .collect()
}

/// The key from its 64 hex digits.
pub fn key_from_hex(hex: &str) -> Result<SigningKey> {
    let hex = hex.trim();
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("{SECRET}: 64 hex digits expected");
    }
    let mut bytes = [0u8; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("checked hex");
    }
    SigningKey::from_bytes(&bytes).map_err(|e| anyhow::anyhow!("{SECRET}: {e}"))
}

/// The public key, as the nodes' `B2_LISTS_KEY`.
pub fn public_hex(key: &SigningKey) -> String {
    key.verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A new secret key, in hex.
pub fn new_secret_hex() -> String {
    let key = SigningKey::random(&mut rand_core::OsRng);
    key.to_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// The event of a list: the previous one when its tags did not change, else a new one
/// signed now.
pub fn relay_set(
    key: &SigningKey,
    name: &str,
    relays: &[String],
    previous: Option<&str>,
    now: i64,
) -> Result<String> {
    let mut tags = vec![vec!["d".to_owned(), name.to_owned()]];
    tags.extend(relays.iter().map(|r| vec!["relay".to_owned(), r.clone()]));
    for r in relays {
        if !r.starts_with("wss://") {
            bail!("[recommended] {name}: {r} is not a wss:// address");
        }
    }
    Ok(keep_or_sign(key, KIND_RELAY_SET, tags, previous, now))
}

/// The event of the Blossom servers: the previous one when they did not change.
pub fn blossom_list(
    key: &SigningKey,
    servers: &[String],
    previous: Option<&str>,
    now: i64,
) -> Result<String> {
    for s in servers {
        if !s.starts_with("https://") {
            bail!("[recommended] blossom_servers: {s} is not an https:// address");
        }
    }
    let tags = servers
        .iter()
        .map(|s| vec!["server".to_owned(), s.clone()])
        .collect();
    Ok(keep_or_sign(key, KIND_BLOSSOM, tags, previous, now))
}

/// The event of the call servers: the previous one when they did not change. Both
/// addresses of each server are `https://` addresses.
pub fn call_list(
    key: &SigningKey,
    servers: &[[String; 2]],
    previous: Option<&str>,
    now: i64,
) -> Result<String> {
    for s in servers.iter().flatten() {
        if !s.starts_with("https://") || s.chars().any(char::is_whitespace) {
            bail!("[recommended] call_servers: {s} is not an https:// address");
        }
    }
    let tags = servers
        .iter()
        .map(|[router, auth]| vec!["server".to_owned(), router.clone(), auth.clone()])
        .collect();
    Ok(keep_or_sign(key, KIND_CALL_SERVERS, tags, previous, now))
}

/// The names of the signed files of the settings, the manifest's description included.
pub fn file_names(r: &Recommended) -> Vec<String> {
    lists(r)
        .iter()
        .map(|(n, _)| format!("{n}.json"))
        .chain((!r.call_servers.is_empty()).then(|| format!("{CALL}.json")))
        .chain([GEOHASH_FILE.to_owned()])
        .collect()
}

/// The event of the proposed channels: the previous one when they did not change. Each
/// link must name its server (`id`), a relay (`relay`), the server's name (`name`) and
/// the channel (`channel`).
pub fn proposed_list(
    key: &SigningKey,
    links: &[String],
    previous: Option<&str>,
    now: i64,
) -> Result<String> {
    let mut tags = Vec::new();
    for link in links {
        let Some(query) = link.strip_prefix(SERVER_LINK) else {
            bail!("[recommended] proposed_channels: {link} is not a {SERVER_LINK} link");
        };
        let param = |k: &str| {
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(n, _)| *n == k)
                .map(|(_, v)| unescape(v))
        };
        let (Some(id), Some(relay), Some(name), Some(channel)) =
            (param("id"), param("relay"), param("name"), param("channel"))
        else {
            bail!("[recommended] proposed_channels: {link} needs id, relay, name and channel");
        };
        if param("code").is_none() {
            bail!("[recommended] proposed_channels: {link} has no code");
        }
        tags.push(vec![
            "group".to_owned(),
            id,
            relay,
            format!("{name}#{channel}"),
            link.clone(),
        ]);
    }
    Ok(keep_or_sign(key, KIND_SIMPLE_GROUPS, tags, previous, now))
}

/// A value of a link, `%XX` decoded.
fn unescape(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(x) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The description of the manifest: the previous one when the manifest did not change.
pub fn manifest_file(
    key: &SigningKey,
    url: &str,
    sha256: &str,
    previous: Option<&str>,
    now: i64,
) -> String {
    let tags = vec![
        vec!["url".to_owned(), url.to_owned()],
        vec!["x".to_owned(), sha256.to_owned()],
        vec!["m".to_owned(), "application/json".to_owned()],
    ];
    keep_or_sign(key, KIND_FILE_METADATA, tags, previous, now)
}

fn keep_or_sign(
    key: &SigningKey,
    kind: u32,
    tags: Vec<Vec<String>>,
    previous: Option<&str>,
    now: i64,
) -> String {
    let pubkey = public_hex(key);
    if let Some(p) = previous.and_then(|p| serde_json::from_str::<Event>(p).ok()) {
        if p.kind == kind && p.pubkey == pubkey && p.tags == tags && p.verify().is_ok() {
            return p.to_json();
        }
    }
    Event::signed(key, now, kind, tags, String::new()).to_json()
}

/// Sends the events to the relays through Tor; returns how many relays accepted all of
/// them. A relay that fails is reported and skipped.
pub async fn send_to_relays(
    relays: &[String],
    events: &[String],
    key: &SigningKey,
    tor: Arc<dyn Connector>,
) -> usize {
    let mut accepted = 0;
    for url in relays {
        match send_to(url, events, key, tor.clone()).await {
            Ok(()) => accepted += 1,
            Err(e) => eprintln!("recommended lists: {url}: {e:#}"),
        }
    }
    accepted
}

async fn send_to(
    url: &str,
    events: &[String],
    key: &SigningKey,
    tor: Arc<dyn Connector>,
) -> Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = relay::spawn(
        url.to_owned(),
        "lists".to_owned(),
        Vec::new(),
        tor,
        tx,
        Some(key.clone()),
    );
    let mut waiting: Vec<String> = Vec::new();
    for e in events {
        let e: Event = serde_json::from_str(e).context("event")?;
        waiting.push(e.id.clone());
        handle.publish(e);
    }
    let deadline = tokio::time::sleep(RELAY_TIMEOUT);
    tokio::pin!(deadline);
    while !waiting.is_empty() {
        tokio::select! {
            _ = &mut deadline => bail!("no answer for {} event(s)", waiting.len()),
            ev = rx.recv() => match ev {
                Some(RelayEvent::Ok { id, accepted, message, .. }) => {
                    if !accepted && !message.starts_with("duplicate") {
                        bail!("refused: {message}");
                    }
                    waiting.retain(|w| *w != id);
                }
                Some(_) => {}
                None => bail!("connection ended"),
            },
        }
    }
    Ok(())
}

/// Reads the secret key: `B2_LISTS_SECRET` of the environment, else its line in the
/// token file next to the settings. `None` when neither has one.
pub fn secret(settings: &Path) -> Result<Option<SigningKey>> {
    let text = match std::env::var(SECRET) {
        Ok(t) if !t.trim().is_empty() => t,
        _ => match crate::config::env_line(settings, SECRET)? {
            Some(t) => t,
            None => return Ok(None),
        },
    };
    key_from_hex(&text).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unchanged_list_keeps_its_signature_and_date() {
        let key = key_from_hex(&new_secret_hex()).unwrap();
        let relays = vec!["wss://a.example".to_owned()];
        let first = relay_set(&key, "dm-relays", &relays, None, 1000).unwrap();
        let again = relay_set(&key, "dm-relays", &relays, Some(&first), 2000).unwrap();
        assert_eq!(first, again);
        let other = vec!["wss://b.example".to_owned()];
        let changed = relay_set(&key, "dm-relays", &other, Some(&first), 2000).unwrap();
        let e: Event = serde_json::from_str(&changed).unwrap();
        assert_eq!(e.created_at, 2000);
        assert!(e.verify().is_ok());
        assert_eq!(e.tags[0], ["d", "dm-relays"]);
        assert_eq!(e.tags[1], ["relay", "wss://b.example"]);
        assert!(relay_set(&key, "dm-relays", &["ws://x".to_owned()], None, 1).is_err());
    }

    #[test]
    fn the_blossom_servers_are_a_server_list() {
        let key = key_from_hex(&new_secret_hex()).unwrap();
        let servers = vec!["https://blossom.example".to_owned()];
        let e: Event =
            serde_json::from_str(&blossom_list(&key, &servers, None, 5).unwrap()).unwrap();
        assert_eq!(e.kind, KIND_BLOSSOM);
        assert_eq!(e.tags, [["server", "https://blossom.example"]]);
        assert!(blossom_list(&key, &["wss://x".to_owned()], None, 5).is_err());
    }

    #[test]
    fn the_call_servers_are_a_moq_server_list() {
        let key = key_from_hex(&new_secret_hex()).unwrap();
        let servers = vec![[
            "https://call.example:4443".to_owned(),
            "https://relay.example/auth".to_owned(),
        ]];
        let text = call_list(&key, &servers, None, 5).unwrap();
        let e: Event = serde_json::from_str(&text).unwrap();
        assert_eq!(e.kind, KIND_CALL_SERVERS);
        assert_eq!(
            e.tags,
            [[
                "server",
                "https://call.example:4443",
                "https://relay.example/auth"
            ]]
        );
        // Unchanged: the same event, the same date.
        assert_eq!(call_list(&key, &servers, Some(&text), 99).unwrap(), text);
        let bad = vec![[
            "wss://call.example".to_owned(),
            "https://a.example".to_owned(),
        ]];
        assert!(call_list(&key, &bad, None, 5).is_err());
        let bad = vec![[
            "https://call.example".to_owned(),
            "https://a example".to_owned(),
        ]];
        assert!(call_list(&key, &bad, None, 5).is_err());
    }

    #[test]
    fn the_proposed_channels_are_a_simple_groups_list() {
        let key = key_from_hex(&new_secret_hex()).unwrap();
        let link = "nodusretis://server?id=a1b2&code=c0de&relay=wss%3A%2F%2Frelay.example&name=NodusRetis&channel=news".to_owned();
        let e: Event = serde_json::from_str(
            &proposed_list(&key, std::slice::from_ref(&link), None, 5).unwrap(),
        )
        .unwrap();
        assert_eq!(e.kind, KIND_SIMPLE_GROUPS);
        assert_eq!(
            e.tags,
            [[
                "group",
                "a1b2",
                "wss://relay.example",
                "NodusRetis#news",
                link.as_str()
            ]]
        );
        let no_channel = "nodusretis://server?id=a1b2&code=c0de&relay=wss%3A%2F%2Fr&name=N";
        assert!(proposed_list(&key, &[no_channel.to_owned()], None, 5).is_err());
        assert!(proposed_list(&key, &["https://x".to_owned()], None, 5).is_err());
    }

    #[test]
    fn the_manifest_is_described_by_its_sha256() {
        let key = key_from_hex(&new_secret_hex()).unwrap();
        let a = manifest_file(&key, "https://x/manifest.json", "ab", None, 10);
        assert_eq!(
            manifest_file(&key, "https://x/manifest.json", "ab", Some(&a), 20),
            a
        );
        let b = manifest_file(&key, "https://x/manifest.json", "cd", Some(&a), 20);
        let e: Event = serde_json::from_str(&b).unwrap();
        assert_eq!(e.kind, KIND_FILE_METADATA);
        assert_eq!(e.tag_value("x"), Some("cd"));
    }

    #[test]
    fn a_bad_secret_is_refused() {
        assert!(key_from_hex("abc").is_err());
        let k = key_from_hex(&new_secret_hex()).unwrap();
        assert_eq!(public_hex(&k).len(), 64);
    }
}
