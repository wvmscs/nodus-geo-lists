// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! The state file `<state>/geo-lists.prom`, in the Prometheus text format: what the last
//! run did, for the supervision (the file target of nodus-metrics-agent, list
//! `geo-lists`). Written at the end of each run, or refused run, to a temporary file then
//! renamed, so that it is never read half written. No port is opened.

use std::path::Path;

use anyhow::{Context, Result};

use crate::checks::{self, Check};

/// The file, in the working directory.
pub const FILE: &str = "geo-lists.prom";

/// What a run leaves for the supervision.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct State {
    pub last_run: i64,
    /// The last run that sent the lists, or found them already sent; kept from the
    /// previous file when this run failed.
    pub last_success: Option<i64>,
    pub checks: Vec<Check>,
    /// Per source: (name, relays read, published, left out).
    pub sources: Vec<(String, usize, usize, usize)>,
    /// Relays of `[recommended] relays` that took the signed lists, and their number.
    pub relays_accepted: Option<(usize, usize)>,
    /// The run ended without an error.
    pub ok: bool,
    /// The figures of the working files (`status.rs`).
    pub summary: Option<crate::status::Summary>,
    /// The monitor step; `None` when the monitor is off.
    pub monitor: Option<crate::monitor::Report>,
    /// The catalogue; `None` when it is off or failed.
    pub catalogue: Option<crate::catalogue::Figures>,
}

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

impl State {
    /// The text of the file.
    pub fn text(&self) -> String {
        let mut t = String::new();
        let mut metric = |name: &str, help: &str, kind: &str, lines: Vec<String>| {
            t.push_str(&format!("# HELP {name} {help}\n# TYPE {name} {kind}\n"));
            for l in lines {
                t.push_str(&format!("{name}{l}\n"));
            }
        };
        metric(
            "geo_lists_build_info",
            "Version of geo-lists (value 1).",
            "gauge",
            vec![format!(
                "{{version=\"{}\",commit=\"{}\"}} 1",
                escape(env!("CARGO_PKG_VERSION")),
                escape(env!("GEO_LISTS_COMMIT"))
            )],
        );
        metric(
            "geo_lists_last_run_timestamp_seconds",
            "End of the last run, refused runs included.",
            "gauge",
            vec![format!(" {}", self.last_run)],
        );
        metric(
            "geo_lists_last_run_ok",
            "1 when the last run ended without an error, else 0.",
            "gauge",
            vec![format!(" {}", u8::from(self.ok))],
        );
        if let Some(s) = self.last_success {
            metric(
                "geo_lists_last_success_timestamp_seconds",
                "End of the last run that published the lists or found them already published.",
                "gauge",
                vec![format!(" {s}")],
            );
        }
        metric(
            "geo_lists_check_ok",
            "1 when the condition of a run holds, else 0.",
            "gauge",
            checks::NAMES
                .iter()
                .filter_map(|n| self.checks.iter().find(|c| c.name == *n))
                .map(|c| format!("{{check=\"{}\"}} {}", c.name, u8::from(c.failure.is_none())))
                .collect(),
        );
        for (name, help, pick) in [
            (
                "geo_lists_source_relays",
                "Relays read from the list of an app.",
                0usize,
            ),
            (
                "geo_lists_published_relays",
                "Relays published for an app.",
                1,
            ),
            (
                "geo_lists_removed_relays",
                "Relays left out because they refuse B2.",
                2,
            ),
        ] {
            if self.sources.is_empty() {
                continue;
            }
            metric(
                name,
                help,
                "gauge",
                self.sources
                    .iter()
                    .map(|(s, read, published, removed)| {
                        let v = [*read, *published, *removed][pick];
                        format!("{{source=\"{}\"}} {v}", escape(s))
                    })
                    .collect(),
            );
        }
        if let Some(s) = &self.summary {
            for (name, help, lines) in s.metrics() {
                metric(name, help, "gauge", lines);
            }
        }
        if let Some(c) = &self.catalogue {
            metric(
                "geo_lists_catalogue_relays",
                "Relays of the catalogue, by last verdict: usable, refused, unknown (no answer), untested.",
                "gauge",
                c.relays
                    .iter()
                    .map(|(s, n)| format!("{{state=\"{s}\"}} {n}"))
                    .collect(),
            );
            if !c.candidates.is_empty() {
                metric(
                    "geo_lists_catalogue_candidates",
                    "Candidates of the catalogue for each use.",
                    "gauge",
                    c.candidates
                        .iter()
                        .map(|(u, n)| format!("{{use=\"{u}\"}} {n}"))
                        .collect(),
                );
            }
        }
        if let Some(m) = &self.monitor {
            metric(
                "geo_lists_monitor_events",
                "Events of the NIP-66 monitor in the last run: accepted, refused, waiting.",
                "gauge",
                vec![
                    format!("{{outcome=\"accepted\"}} {}", m.accepted),
                    format!("{{outcome=\"refused\"}} {}", m.refused),
                    format!("{{outcome=\"waiting\"}} {}", m.waiting),
                ],
            );
            metric(
                "geo_lists_monitor_relays",
                "Relays that receive the events of the monitor.",
                "gauge",
                vec![format!(" {}", m.relays)],
            );
            metric(
                "geo_lists_monitor_relays_reached",
                "Relays of the monitor that answered, or that had nothing to receive.",
                "gauge",
                vec![format!(" {}", m.reached)],
            );
        }
        if let Some((accepted, total)) = self.relays_accepted {
            metric(
                "geo_lists_relays_accepted",
                "Relays that took the signed lists.",
                "gauge",
                vec![format!(" {accepted}")],
            );
            metric(
                "geo_lists_relays_total",
                "Relays where the signed lists are published.",
                "gauge",
                vec![format!(" {total}")],
            );
        }
        t
    }

    /// The date of the last success in the file already written, if any.
    pub fn previous_success(dir: &Path) -> Option<i64> {
        let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("geo_lists_last_success_timestamp_seconds "))
            .and_then(|v| v.trim().parse().ok())
    }

    /// Writes the file in `dir`: a temporary file, then renamed.
    pub fn write(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        let tmp = dir.join(format!(".{FILE}.new"));
        std::fs::write(&tmp, self.text()).with_context(|| tmp.display().to_string())?;
        std::fs::rename(&tmp, dir.join(FILE)).with_context(|| dir.join(FILE).display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_keeps_the_last_success() {
        let d = tempfile::tempdir().unwrap();
        let ok = State {
            last_run: 100,
            last_success: Some(100),
            checks: checks::NAMES
                .iter()
                .map(|n| Check {
                    name: n,
                    failure: None,
                })
                .collect(),
            sources: vec![("ios".into(), 300, 290, 10)],
            relays_accepted: Some((2, 2)),
            ok: true,
            summary: Some(crate::status::Summary::default()),
            monitor: None,
            catalogue: None,
        };
        ok.write(d.path()).unwrap();
        let text = std::fs::read_to_string(d.path().join(FILE)).unwrap();
        // E37: no metric of the monitor when it is off.
        assert!(!text.contains("geo_lists_monitor"));
        let mut on = ok.clone();
        on.monitor = Some(crate::monitor::Report {
            accepted: 3,
            refused: 1,
            waiting: 2,
            relays: 2,
            reached: 1,
        });
        let t = on.text();
        assert!(t.contains("geo_lists_monitor_events{outcome=\"waiting\"} 2\n"));
        assert!(t.contains("geo_lists_monitor_relays_reached 1\n"));
        assert!(text.contains("geo_lists_last_success_timestamp_seconds 100\n"));
        assert!(text.contains("geo_lists_check_ok{check=\"tor\"} 1\n"));
        assert!(text.contains("geo_lists_removed_relays{source=\"ios\"} 10\n"));
        assert!(text.contains("geo_lists_relays_total 2\n"));
        assert!(text.contains("geo_lists_build_info{version=\""));
        assert!(text.contains("geo_lists_last_run_ok 1\n"));
        assert!(text.contains("geo_lists_union_relays{state=\"untested\"} 0\n"));
        assert!(text.contains("geo_lists_retention_known{class=\"nip29\"} 0\n"));
        // A refused run: the date of the last success stays, the failed check shows.
        let refused = State {
            last_run: 200,
            last_success: State::previous_success(d.path()),
            checks: vec![Check {
                name: "push",
                failure: Some("expired".into()),
            }],
            ..State::default()
        };
        refused.write(d.path()).unwrap();
        let text = std::fs::read_to_string(d.path().join(FILE)).unwrap();
        assert!(text.contains("geo_lists_last_run_timestamp_seconds 200\n"));
        assert!(text.contains("geo_lists_last_success_timestamp_seconds 100\n"));
        assert!(text.contains("geo_lists_check_ok{check=\"push\"} 0\n"));
        assert!(text.contains("geo_lists_last_run_ok 0\n"));
        // No temporary file left.
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
