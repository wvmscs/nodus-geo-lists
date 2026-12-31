// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test of the relays (A6 of geohash-relays), through Tor. It is the run of
//! `geohash_relays_net::qualify::run`, with one difference: the NIP-11 documents are also
//! kept as they were read. `a6::Nip11` keeps only the requirements; the monitor and the
//! catalogue also need the supported NIPs, the software and its version.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use geohash_relays::a6::{Finding, Prober, Verdict};
use geohash_relays::params::{A6_PROBE_CELL, KIND_CHANNEL};
use geohash_relays_net::connector::Connector;
use geohash_relays_net::nostr::{unix_now, Event};
use geohash_relays_net::ports::{ConnectorFetch, Fetching, HttpFetch, SystemClock};
use geohash_relays_net::runner::Runner;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// The NIP-11 documents read, by address as the prober gives it.
type Documents = Arc<Mutex<BTreeMap<String, String>>>;

/// A fetch of the NIP-11 documents that keeps each document it gives.
struct Keeping {
    inner: ConnectorFetch,
    documents: Documents,
}

impl HttpFetch for Keeping {
    fn nip11<'a>(&'a self, relay: &'a str) -> Fetching<'a> {
        Box::pin(async move {
            let got = self.inner.nip11(relay).await;
            if let Ok(Some(json)) = &got {
                if let Ok(mut d) = self.documents.lock() {
                    d.insert(relay.to_owned(), json.clone());
                }
            }
            got
        })
    }
}

/// The outcome of a test run.
pub struct Run {
    pub prober: Prober,
    /// The run ended before its time limit.
    pub complete: bool,
    /// The NIP-11 document of each relay that gave one, as read.
    pub documents: BTreeMap<String, String>,
}

/// Tests `relays` (normalised): NIP-11 documents, and a test event each when `probe`.
/// Gives up after `limit`.
pub async fn run(
    relays: Vec<String>,
    connector: Arc<dyn Connector>,
    probe: bool,
    limit: Duration,
) -> Run {
    let mut tests = BTreeMap::new();
    if probe {
        let key = crate::retention::new_key();
        let now = unix_now();
        for (i, r) in relays.iter().enumerate() {
            let e = Event::signed(
                &key,
                now,
                KIND_CHANNEL,
                vec![vec!["g".into(), A6_PROBE_CELL.into()]],
                format!("geohash-relays probe {i}"),
            );
            tests.insert(r.clone(), e.meta());
        }
    }
    let documents: Documents = Arc::default();
    let runner = Runner {
        connector: connector.clone(),
        clock: Arc::new(SystemClock),
        fetch: Some(Arc::new(Keeping {
            inner: ConnectorFetch(connector),
            documents: documents.clone(),
        })),
        isolation: "qualify".into(),
        tick: Duration::from_secs(1),
    };
    let (stop, stop_rx) = watch::channel(false);
    let timeout = stop.clone();
    let timer = tokio::spawn(async move {
        tokio::time::sleep(limit).await;
        let _ = timeout.send(true);
    });
    let prober = Prober::new(relays, tests, &[]);
    let prober = runner
        .run(prober, stop_rx, move |p: &Prober| {
            if p.done() {
                let _ = stop.send(true);
            }
        })
        .await;
    timer.abort();
    let complete = prober.done();
    let documents = documents.lock().map(|d| d.clone()).unwrap_or_default();
    Run {
        prober,
        complete,
        documents,
    }
}

/// What NIP-66 publishes of a relay: the requirements as data, never parsed from the
/// text of the refusals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirements {
    pub auth: bool,
    pub payment: bool,
    pub writes: bool,
    /// From the NIP-11 document only (`min_pow_difficulty` > 0); absent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pow: Option<bool>,
}

/// What a test found that the monitor and the catalogue use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// `None`: nothing certain (no NIP-11 document and no successful write test, or a
    /// certificate or a redirection refused).
    pub requirements: Option<Requirements>,
    /// The NIPs that the NIP-11 document declares; `None` without a document.
    pub nips: Option<Vec<u32>>,
    /// The write test (kind 20000): `None` when none was made.
    pub write_test: Option<bool>,
    pub software: Option<String>,
    pub version: Option<String>,
}

/// The fields of a NIP-11 document that `a6::Nip11` drops.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extra {
    pub nips: Vec<u32>,
    pub software: Option<String>,
    pub version: Option<String>,
}

impl Extra {
    /// Reads them; unknown or ill-typed values are ignored. `None` when the text is not a
    /// JSON object.
    pub fn parse(json: &str) -> Option<Extra> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let o = v.as_object()?;
        let text = |k: &str| {
            o.get(k)
                .and_then(serde_json::Value::as_str)
                .map(|s| s.chars().take(200).collect::<String>())
                .filter(|s| !s.trim().is_empty())
        };
        let mut nips: Vec<u32> = o
            .get("supported_nips")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_u64())
            .filter_map(|n| u32::try_from(n).ok())
            .filter(|n| *n < 10_000)
            .collect();
        nips.sort_unstable();
        nips.dedup();
        Some(Extra {
            nips,
            software: text("software"),
            version: text("version"),
        })
    }
}

/// What the verdict, the NIP-11 document (parsed and as read) of a relay give.
pub fn found(
    verdict: &Verdict,
    nip11: Option<&geohash_relays::a6::Nip11>,
    document: Option<&str>,
) -> Found {
    let blocked = verdict
        .refusals
        .iter()
        .any(|f| matches!(f, Finding::Certificate | Finding::Redirect));
    if blocked {
        return Found::default();
    }
    // A probe counts only when the relay answered it; then the test event was refused
    // (R9) or it worked.
    let write_test = verdict
        .probed
        .then(|| !verdict.refusals.contains(&Finding::Kind20000));
    let extra = nip11.and(document.and_then(Extra::parse));
    let requirements = match (nip11, write_test) {
        (_, Some(true)) => Some(Requirements {
            auth: false,
            payment: false,
            writes: false,
            pow: nip11.map(|n| n.min_pow_difficulty > 0),
        }),
        (Some(n), _) => Some(Requirements {
            auth: n.auth_required,
            payment: n.payment_required,
            writes: n.restricted_writes,
            pow: Some(n.min_pow_difficulty > 0),
        }),
        (None, _) => None,
    };
    Found {
        requirements,
        nips: nip11.map(|_| extra.as_ref().map(|e| e.nips.clone()).unwrap_or_default()),
        write_test,
        software: extra.as_ref().and_then(|e| e.software.clone()),
        version: extra.and_then(|e| e.version),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geohash_relays::a6::Nip11;

    const DOC: &str = r#"{"name":"x","supported_nips":[1,42,11,42,"x"],"software":"strfry","version":"1.0","limitation":{"auth_required":true,"min_pow_difficulty":0}}"#;

    #[test]
    fn the_document_gives_the_nips_and_the_software() {
        let e = Extra::parse(DOC).unwrap();
        assert_eq!(e.nips, [1, 11, 42]);
        assert_eq!(e.software.as_deref(), Some("strfry"));
        assert_eq!(e.version.as_deref(), Some("1.0"));
        assert!(Extra::parse("not json").is_none());
    }

    #[test]
    fn the_requirements_come_from_the_data() {
        let n = Nip11::parse(DOC).unwrap();
        let v = Verdict::of(Some(&n), None);
        let f = found(&v, Some(&n), Some(DOC));
        let r = f.requirements.unwrap();
        assert!(r.auth && !r.payment && !r.writes);
        assert_eq!(r.pow, Some(false));
        assert_eq!(f.nips.unwrap(), [1, 11, 42]);
        assert_eq!(f.write_test, None);
        // No document and no probe: nothing certain.
        let none = found(&Verdict::default(), None, None);
        assert_eq!(none, Found::default());
    }

    #[test]
    fn a_refused_certificate_gives_nothing() {
        let v = Verdict {
            refusals: vec![Finding::Certificate],
            warnings: vec![],
            probed: true,
        };
        assert_eq!(found(&v, None, None), Found::default());
    }

    #[test]
    fn a_successful_write_test_prevails_over_the_document() {
        let n = Nip11::parse(DOC).unwrap();
        let v = Verdict {
            refusals: vec![],
            warnings: vec![],
            probed: true,
        };
        let f = found(&v, Some(&n), Some(DOC));
        assert!(!f.requirements.unwrap().auth);
        assert_eq!(f.write_test, Some(true));
        let refused = Verdict {
            refusals: vec![Finding::Kind20000],
            warnings: vec![],
            probed: true,
        };
        let f = found(&refused, None, None);
        assert_eq!(f.write_test, Some(false));
        assert_eq!(f.requirements, None);
    }
}
