<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists: requirements and their checks

Each requirement has a check. « Test » means `cargo test` in this repository. The build
script runs these tests before each package. « Start » means the checks that the program does before each run, and that
`geo-lists check` prints.

French version: [SPEC.fr.md](SPEC.fr.md).

## Requirements

| # | Requirement | Check |
| --- | --- | --- |
| E1 | Read the iOS and Android lists where each app reads them, through Tor. | Test: the built-in `[[source]]` addresses are those of the apps' code at a fixed commit (`tests/upstream/apps.toml`). Start: Tor connects. Metric `geo_lists_source_relays`. |
| E2 | Apply the apps' rules to each list (parse, normalise). | Test |
| E3 | One entry per server in the union. | Test |
| E4 | Each run tests 1/`rotation_days` of the relays, new and moved ones first. | Test |
| E5 | Remove only the relays that refuse B2; every other line stays, in its order. | Test |
| E6 | An unchanged manifest keeps its date. | Test |
| E7 | A list the app would refuse is ignored; the previous copy stays. | Test |
| E8 | The signed lists are readable by the nodes. | Test: the signed files are valid and signed by the key of `[recommended] public_key`. The tests of `crates/b2-lists` read `tests/signed/` with the nodes' own checks. |
| E9 | All files go in one commit. | Test, against a fake server |
| E10 | The signed lists are also on the relays of `[recommended] relays`. | Metrics `geo_lists_relays_accepted` and `geo_lists_relays_total` |
| E11 | `geohash.json` gives the SHA-256 of the `manifest.json` written. | Test |
| E12 | Lists and relays only through Tor, never directly. | Start: no run without Tor. Test: the network library is built without its default features and with `console` and `arti` only; its type of direct connection does not exist then. The test also checks that no other crate uses the library. |
| E13 | Nothing runs as root. The `.deb` refuses `apt install` and `dpkg -i`. | Test of `preinst`. The build script refuses to run as root. |
| E14 | The token and the secret key are only in `geo-lists.env` (mode 600), never printed. | Tests: the file mode; no output of `setup`, `keygen` or `settings` holds the secret. |
| E15 | The services are valid and point to the program. | Test |
| E16 | One run every day. | Metric `geo_lists_last_run_timestamp_seconds` |
| E17 | Static packages, musl, x86_64 and aarch64. | The build script checks that each program is statically linked. |
| E18 | Dependencies do not change by themselves. | `Cargo.lock` with `--locked`; Rust pinned in `rust-toolchain.toml`; zig and cargo-zigbuild pinned in the build script, which refuses other versions. |
| E19 | A man page in each package, English and French. | The build script writes it; the man page check of `nodus-man` passes. |
| E20 | A failure is reported. | State file; the supervision alerts after 26 hours without a success, or when a check is 0. |
| E21 | The clock is right. | Start: at most 5 minutes from the `Date` of GitHub's answer. |
| E22 | The secret key is the one the nodes know. | Start: the public key of `B2_LISTS_SECRET` is `[recommended] public_key`. Else the run is refused. |
| E23 | The GitHub token is valid and can write. | Start: the repository answers 200 with the write permission. |
| E24 | An update keeps the settings, the token, the key and the working files. | Test of an update of an older account |
| E25 | Each setting has one source. | The default values are in the program. The settings file shows them in comments. `geo-lists settings` gives the source of each value. Test: the template, without its `#`, gives the program's values. |
| E26 | Retention time: a relay that deletes an ephemeral event after 300 s gives `keep.ephemeral` = 240; a relay that accepts without storing gives 0. | Test, against a simulated relay |
| E27 | A relay that refuses kind 29420 is measured with the presence (kind 20001, probe cell). T and P refused: no value. | Test |
| E28 | A relay that asks for AUTH to read gives `auth_read` = true and a value; a reading refused after AUTH gives no value. | Test |
| E29 | A relay that keeps kind 1059 for 3 days gives `keep.1059` = 172800 after the point of 4 days. | Test |
| E30 | The measurement group is created once, signed by the key derived from the key of the lists, which is never written. | Test |
| E31 | 2 witnesses and 20 requests at most a week per relay, 30 s apart at least. One request per key that answers AUTH: the witnesses `nip29` have their own. | Test |
| E32 | Two runs without change write the same `retention.json`. | Test |
| E33 | `retention.json` is written at each run. The manifest names it only with `[retention] publish = true`, with every field of a list entry. The node's reading of the published versions accepts this manifest. | Test. Test of the node's reading: `crates/b2-geohash/tests/manifest_retention.rs`. |
| E34 | A point is read at its age, never before; its value is the point. A point passed over does not lower the value. `retention-state.json` is readable by its account only (mode 600). | Test |
| E35 | `geo-lists status` and `geo-lists.prom` give the same figures: relays of the union by last verdict, retention times known and 0 by class, witnesses in progress, outcome of the last run. `status` reads the working files only. | Tests |
| E36 | The witnesses are saved in `retention-state.json` when they are written, then at each point read: a run that stops keeps them. One run at a time: a run holds a lock on `running.txt`, which the kernel releases when its process ends, and a run does not start while the lock is held; `geo-lists status` gives the run in progress, or the run that stopped before its end. | Tests |
| E37 | Without `[monitor] enabled = true`, nothing changes: no key asked, no event, no metric. | Test: `enabled` is false in the template and by default; no metric of the monitor when it is off. Reading: `run_steps` calls the monitor step only when it is on. |
| E38 | Each verdict gives its kind 30166 event, or none: `usable`, refused for AUTH, payment, restricted writes or proof of work (`R` tags), refused in the write test (`k` = `!20000`): an event. A certificate or a redirection refused, no answer, an address with a path: no event. | Test, one case for each row, with and without a write test |
| E39 | `d` has one form for one server, with a final `/`. | Test: `host`, `wss://HOST`, `host:443` and `host/` give `wss://host/`; `host:7447` keeps its port; a path gives no event. |
| E40 | Another reader understands the events. | Test: `a2::Report::parse` of geohash-relays gives back the relay, the requirements and the kinds; the signature is valid. |
| E41 | `created_at` is the time of the test, also when the event is sent again later. | Test: a refused send, then a second run: same `created_at`. |
| E42 | `k` and the checks `open`, `read` and `write` appear only with a write test. | Test: `probe = false` gives none of them. |
| E43 | The requirements come from the data, not from the text of `refusals`. A `health.json` of 0.6.2 is readable. | Test: a file of 0.6.2 loads, and gives no event. |
| E44 | Kinds 0, 10166 and 10002 are signed again only when they change, content included. | Test: two runs give the same events; a new `about` gives a new kind 0 only. |
| E45 | At most `events_per_sec` events a second to one relay. | Test with a simulated relay: the arrival times. |
| E46 | A refusal does not stop the next events. `rate-limited:` or no answer stops the relay for this run. | Test with a simulated relay, for each answer |
| E47 | A failure of the monitor never stops the lists. The run stays `ok`; the journal and the metrics show the failure. | Test: without the key, the step gives 0 relay reached and no error. |
| E48 | The monitor key is not the key of the lists, and is never printed. | Tests: the key of the lists is refused as monitor key; `keygen`, `keygen --monitor` and `settings` never print a secret. |
| E49 | Everything goes through Tor. | Test E12, unchanged: no new feature of the network library. |
| E50 | `monitor-state.json` does not grow. | Test: a run with the same verdicts gives the same file; a relay removed from the lists leaves it. |
| E51 | The catalogue never changes the geohash lists nor the signed lists (`dm-relays` included). | Test: the same inputs, with and without a full catalogue, give the same bytes in `published/` and `published-lists/`. The settings: catalogue off, measures at 0, `automatic` empty. |
| E52 | A failure or the time limit of the catalogue never stops the lists. | Test: seeds down: the step ends within its limit, without an error, and writes only `catalogue.json`. |
| E53 | The geohash relays keep their rotation and are tested first; the catalogue copies their verdicts. | Tests: 3,300 relays: the plan of the catalogue has 110 relays and no geohash relay; the verdicts of `health.json` are copied. |
| E54 | A source never makes a relay usable. | Test: a relay of a kind 30166 report stays `untested` until its own test. |
| E55 | A hostile address is refused. | Test: `localhost`, private addresses, a user name in the address, 300 bytes: none enters. |
| E56 | One author cannot fill the catalogue. | Test: a list of 10,000 relays: only the first 50 are kept; the newest list of an author counts; the kind 30166 reports of one author give 50 relays at most. A full catalogue still takes the relays of the lists. |
| E57 | Discovery goes through Tor, without the feature `census` of the network library. | Test E12, unchanged. |
| E58 | `candidates` applies the table « Candidates for each use » of the README. | Tests: one relay for each reason to be left out, and the order of the others; the command prints the candidates, then with `--why` the relays left out and their reason. |
| E59 | A relay without an answer is tested less often, then again when it answers. | Tests: 3 failures: next test after 90 days; one answer: the normal rotation; a relay that the time limit kept from a test gets no verdict and no failure. |
| E60 | The catalogue does not grow without limit. | Test: a second run with the same sources gives the same file; a relay without a source for 90 days and without an answer leaves. |
| E61 | The retention measure covers at most `measure` candidates of each use (20 at most). These relays are not in `retention.json`. | Tests: 30 candidates, `measure = 20`: 20 relays; `measure = 0`: none, so no event written for the catalogue; a candidate measured is not in `retention.json` until a list names it; `measure = 21` is a settings error. |
| E62 | The directory test gives the result of the table « Directory test » of the README, on at most `directory_test` candidates, and asks for the deletion of its event. | Test: one simulated relay for each row of the table. The reading is a new connection that never answers AUTH. The deletion request has the key of the event. `directory_test = 0`: no relay tested. A result, « Unknown » included, waits for the next rotation. |
| E63 | Without `automatic`, no signed list changes because of the catalogue. | Test: a catalogue full of good candidates, `automatic = []`: the settings as they are, no `automatic.json`; E51 gives the same bytes. |
| E64 | An automatic list follows the rules of « Automatic choice » of the README. | Tests: relays of the settings kept first, size limit, candidate not verified, better candidate ignored, removal after 3 failures, one change a run, a relay that the settings now name, return to the settings. |
| E65 | A wrong value of `automatic` is refused when the settings are read. | Test: `dm-relays`, `ios`, `geohash`, and `inbox-relays` with `measure = 0`, `directory-relays` with `directory_test = 0`: a clear error each time. |
| E66 | `[recommended] call_servers` gives `call-servers.json`: a « MoQ server list » of Nests (kind 10112), one `server` tag per server (MoQ router, then access service), in order, signed again only when it changes. Empty: no file. An address that is not `https://` is refused. | Tests: the tags and the kind; the same event when nothing changed; a `wss://` address and an address with a space refused; the reference file `tests/signed/call-servers.json`, read by the nodes. |

## State file

At the end of each run, refused or not, the program writes `<state>/geo-lists.prom`, in the
Prometheus text format. It writes a temporary file, then renames it: the file is never read
half written. It opens no port.

| Metric | Meaning |
| --- | --- |
| `geo_lists_build_info{version,commit}` | 1 |
| `geo_lists_last_run_timestamp_seconds` | Time of the last run |
| `geo_lists_last_success_timestamp_seconds` | Time of the last run that sent the lists or found them already sent |
| `geo_lists_check_ok{check}` | 1 or 0 for `token`, `push`, `clock`, `key`, `tor` |
| `geo_lists_source_relays{source}` | Relays read from each list |
| `geo_lists_published_relays{source}` | Relays published for each list |
| `geo_lists_removed_relays{source}` | Relays left out of each list |
| `geo_lists_relays_accepted`, `geo_lists_relays_total` | Relays that accepted the signed lists, of those given |
| `geo_lists_last_run_ok` | 1 when the last run ended without an error, else 0. |
| `geo_lists_union_relays{state}` | Relays of the union of the geohash lists, by last verdict: `usable`, `refused`, `unknown` (no answer), `untested` (not tested yet). |
| `geo_lists_retention_relays` | Relays in `retention.json`. |
| `geo_lists_retention_known{class}` | Relays with a retention time, for each class: `ephemeral`, `1059`, `nip29`. |
| `geo_lists_retention_zero{class}` | Relays that keep nothing (retention time 0), for each class. |
| `geo_lists_retention_witnesses` | Witnesses of the retention time that still follow points. |

Alerts: `time() - geo_lists_last_success_timestamp_seconds > 26 * 3600`,
`geo_lists_last_run_ok == 0`, or a `geo_lists_check_ok == 0`.

## Data kept

| Item of the state folder | Kept | Removed |
| --- | --- | --- |
| `upstream/<source>.csv` | The last valid copy | Replaced when the upstream list changes |
| `state.json`, `union.csv` | The last state | Written again each run |
| `health.json` | One verdict per relay of the union | A relay gone from the union leaves at the next run |
| `retention-state.json` | The witnesses in progress of each relay of the lists, with their measure keys | A relay gone from every list, and a witness that can no longer change a value, leave at the next run |
| `published/`, `published-lists/` | The files of the last run | A file no longer published leaves |
| `geo-lists.prom`, `last-run.txt` | The last state | Written again each run |
| `running.txt` | The run in progress | Emptied at the end of the run |
| `tor/` | Tor's directory cache | By Tor |

Nothing grows from day to day, except Tor's cache, which Tor limits. A test checks that a
second run with the same lists writes nothing more.

## Estimates for one run a day

| Resource | Estimate |
| --- | --- |
| Disk | Less than 1 MB without `tor/`; some tens of MB for `tor/` |
| Network | About 100 kB for the two lists, about 50 NIP-11 documents of about 1 kB, one commit of less than 100 kB on the days of change, 4 signed events to 2 relays, and the start of Tor (some MB) |
| Processor | Some seconds; the run lasts mostly the time the relays take to answer (at most `limit_secs`), then the measure of the retention time (at most 65 minutes) |
| Memory | Some tens of MB during the run (Tor client); little between runs |

The state file gives the real counts of each run.

## Key of the lists

| Case | What happens |
| --- | --- |
| Backup | An offline copy of the line `B2_LISTS_SECRET=`. Nothing copies it automatically. |
| New server | The settings, the token file and the state folder are copied. Without the right key, the run is refused (E22): the program never publishes under another key. |
| Lost or stolen key | The nodes keep their last lists. A new key reaches them only with a version of B2 that carries the new `B2_LISTS_KEY`. |
| End of service | The nodes keep their last lists without a time limit. The supervision alerts after 26 hours. |
| Expired token | The run is refused (E23); the supervision alerts. The token is replaced without a restart. |
