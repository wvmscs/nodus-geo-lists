// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The automatic choice: geo-lists completes the signed lists of `[catalogue] automatic`
//! with candidates of the catalogue.
//!
//! - The relays of `[recommended]` are always kept, first and in their order. The program
//!   only adds relays after them, up to `automatic_size` relays in all.
//! - Only a candidate that passed the real test of its use is added: the retention
//!   measure, or the directory test for `directory-relays`.
//! - An added relay stays while it meets the requirements, even when a better one
//!   appears. It leaves when it no longer meets them, or after 3 tests in a row without an
//!   answer.
//! - At most one relay is added and one removed, for each list and each run.
//! - When a use leaves `automatic`, its list returns to the relays of `[recommended]`.
//!
//! The added relays are kept in `<state>/automatic.json`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::candidates;
use crate::catalogue::{Catalogue, QUIET_AFTER};
use crate::retention::Store;

pub const FILE: &str = "automatic.json";

/// The relays added to each list (use → relays, in the order of their addition).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub lists: BTreeMap<String, Vec<String>>,
}

impl Added {
    pub fn load(dir: &Path) -> Result<Added> {
        match crate::read_opt(&dir.join(FILE))? {
            Some(t) => serde_json::from_str(&t).context(FILE),
            None => Ok(Added::default()),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut s = serde_json::to_string_pretty(self).expect("the added relays serialise");
        s.push('\n');
        crate::write_if_changed(&dir.join(FILE), &s)?;
        Ok(())
    }
}

/// A change of a list, for the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added { url: String, why: String },
    Removed { url: String, why: String },
}

/// Why an added relay of `use_` leaves its list, or `None` when it stays.
fn leaves(use_: &str, url: &str, cat: &Catalogue) -> Option<String> {
    let Some(e) = cat.relays.get(url) else {
        return Some("no longer in the catalogue".into());
    };
    if e.failures >= QUIET_AFTER {
        return Some(format!("{} tests in a row without an answer", e.failures));
    }
    // A relay without an answer at its last test stays until its third failure.
    if e.state == "unknown" {
        return None;
    }
    candidates::reason(use_, e).map(str::to_owned)
}

/// The candidate passed the real test of its use.
fn verified(use_: &str, c: &candidates::Candidate) -> bool {
    match use_ {
        "directory-relays" => c.verified,
        // The relay keeps the events of the class of the use.
        "inbox-relays" | "server-relays" => c.keep > Some(0),
        // The relay accepted the ephemeral witness: its retention time is measured.
        _ => c.keep.is_some(),
    }
}

/// The relays added to `use_` after this run, and the changes. `settings`: the relays of
/// `[recommended]` for this use; `before`: the relays added by the previous runs.
pub fn choose(
    use_: &str,
    settings: &[String],
    before: &[String],
    size: usize,
    cat: &Catalogue,
    store: &Store,
) -> (Vec<String>, Vec<Change>) {
    let norm = |u: &str| geohash_relays::directory::normalize_url(u).unwrap_or_else(|| u.into());
    let fixed: Vec<String> = settings.iter().map(|u| norm(u)).collect();
    // A relay now in the settings is no longer an added relay: this is not a change.
    let mut added: Vec<String> = before
        .iter()
        .filter(|u| !fixed.contains(u))
        .cloned()
        .collect();
    let mut changes = Vec::new();
    // At most one removal: the first added relay that leaves, else the last added relay
    // when the list is too long.
    let removal = added
        .iter()
        .enumerate()
        .find_map(|(i, u)| leaves(use_, u, cat).map(|why| (i, why)))
        .or_else(|| {
            (fixed.len() + added.len() > size && !added.is_empty()).then(|| {
                (
                    added.len() - 1,
                    format!("more than automatic_size = {size} relays"),
                )
            })
        });
    if let Some((i, why)) = removal {
        let url = added.remove(i);
        changes.push(Change::Removed { url, why });
    }
    // At most one addition, when there is room and nothing was removed for a failure.
    if fixed.len() + added.len() < size {
        let removed: Vec<&str> = changes
            .iter()
            .map(|c| match c {
                Change::Removed { url, .. } | Change::Added { url, .. } => url.as_str(),
            })
            .collect();
        let best = candidates::of(use_, cat, store)
            .0
            .into_iter()
            .filter(|c| verified(use_, c))
            .find(|c| {
                !fixed.contains(&c.url) && !added.contains(&c.url) && !removed.contains(&&*c.url)
            });
        if let Some(c) = best {
            let why = match (c.keep, use_) {
                (_, "directory-relays") => {
                    format!("directory test passed, in {} relay list(s)", c.lists)
                }
                (Some(k), _) => format!("best candidate, keeps {k} s"),
                (None, _) => "best candidate".into(),
            };
            added.push(c.url.clone());
            changes.push(Change::Added { url: c.url, why });
        }
    }
    (added, changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::candidates::Outcome;
    use crate::catalogue::Entry;
    use crate::probe::Requirements;
    use crate::retention::{Class, RelayState, Witness};

    fn free() -> Requirements {
        Requirements {
            auth: false,
            payment: false,
            writes: false,
            pow: Some(false),
        }
    }

    fn good(lists: usize) -> Entry {
        Entry {
            state: "usable".into(),
            requirements: Some(free()),
            nips: Some(vec![1, 42]),
            lists,
            ..Entry::default()
        }
    }

    fn keeps(store: &mut Store, url: &str, seconds: u64) {
        let mut s = RelayState::default();
        let mut w = Witness::refused(Class::GiftWrap, 0);
        w.refused = false;
        w.value = Some(seconds);
        s.witnesses.push(w);
        store.relays.insert(url.into(), s);
    }

    fn urls(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// E64: each rule of « Automatic choice ».
    #[test]
    fn the_rules_of_the_automatic_choice() {
        let mut cat = Catalogue::default();
        let mut store = Store::default();
        for (u, k) in [("wss://a", 900), ("wss://b", 800), ("wss://c", 700)] {
            cat.relays.insert(u.into(), good(1));
            keeps(&mut store, u, k);
        }
        // Not verified: no retention measured.
        cat.relays.insert("wss://unmeasured".into(), good(50));
        let settings = urls(&["wss://fixed1/", "wss://fixed2"]);
        let use_ = "inbox-relays";

        // Relays of the settings kept first; one addition a run; candidate not verified
        // ignored.
        let (added, ch) = choose(use_, &settings, &[], 4, &cat, &store);
        assert_eq!(added, urls(&["wss://a"]));
        assert!(matches!(&ch[..], [Change::Added { url, .. }] if url == "wss://a"));
        let (added, _) = choose(use_, &settings, &added, 4, &cat, &store);
        assert_eq!(added, urls(&["wss://a", "wss://b"]));

        // Size limit: the settings and the added relays, 4 in all.
        let (same, ch) = choose(use_, &settings, &added, 4, &cat, &store);
        assert_eq!(same, added);
        assert!(ch.is_empty());

        // A better candidate is ignored: the added relays stay.
        cat.relays.insert("wss://best".into(), good(9));
        keeps(&mut store, "wss://best", 99_999);
        let (same, _) = choose(use_, &settings, &added, 4, &cat, &store);
        assert_eq!(same, added);

        // Removal after 3 failures; one or two failures: it stays.
        cat.relays.get_mut("wss://a").unwrap().state = "unknown".into();
        cat.relays.get_mut("wss://a").unwrap().failures = 2;
        let (same, _) = choose(use_, &settings, &added, 4, &cat, &store);
        assert_eq!(same, added);
        cat.relays.get_mut("wss://a").unwrap().failures = 3;
        let (after, ch) = choose(use_, &settings, &added, 4, &cat, &store);
        // One removal and one addition in the same run, never the removed relay again.
        assert_eq!(after, urls(&["wss://b", "wss://best"]));
        assert_eq!(ch.len(), 2);

        // A relay that no longer meets the requirements leaves; one removal a run.
        cat.relays.get_mut("wss://b").unwrap().requirements = Some(Requirements {
            payment: true,
            ..free()
        });
        cat.relays.get_mut("wss://best").unwrap().nips = Some(vec![1]);
        let (after, ch) = choose(use_, &settings, &after, 4, &cat, &store);
        assert_eq!(
            ch.iter()
                .filter(|c| matches!(c, Change::Removed { .. }))
                .count(),
            1
        );
        assert_eq!(after.first().map(String::as_str), Some("wss://best"));

        // A relay that the settings now name is no longer an added relay.
        let settings = urls(&["wss://fixed1", "wss://best"]);
        let (after, _) = choose(use_, &settings, &after, 4, &cat, &store);
        assert!(!after.contains(&"wss://best".to_owned()));
    }

    /// E64: a smaller automatic_size removes one added relay a run.
    #[test]
    fn a_smaller_size_removes_one_relay_a_run() {
        let mut cat = Catalogue::default();
        let mut store = Store::default();
        for u in ["wss://a", "wss://b"] {
            cat.relays.insert(u.into(), good(1));
            keeps(&mut store, u, 60);
        }
        let before = urls(&["wss://a", "wss://b"]);
        let (after, ch) = choose("inbox-relays", &[], &before, 1, &cat, &store);
        assert_eq!(after, urls(&["wss://a"]));
        assert_eq!(ch.len(), 1);
    }

    /// The real test of directory-relays is the directory test.
    #[test]
    fn directory_relays_need_the_directory_test() {
        let mut cat = Catalogue::default();
        let mut e = good(3);
        cat.relays.insert("wss://x".into(), e.clone());
        let store = Store::default();
        let (added, _) = choose("directory-relays", &[], &[], 4, &cat, &store);
        assert!(added.is_empty(), "not verified");
        e.directory = Some(candidates::DirectoryTest {
            outcome: Outcome::Passed,
            at: 1,
        });
        cat.relays.insert("wss://x".into(), e);
        let (added, _) = choose("directory-relays", &[], &[], 4, &cat, &store);
        assert_eq!(added, urls(&["wss://x"]));
    }
}
