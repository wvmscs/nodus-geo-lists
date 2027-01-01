<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Keeps up to date the geohash relay lists that B2 nodes read from the public repository
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (directory `geohash/`),
beyond the copies built into `b2` (`crates/b2-geohash/lists/` of wvmscs/nodus-retis, refreshed from them before
each release by `scripts/mk_install/geo-lists-refresh.sh (wvmscs/nodus-retis)`). One static program with Tor
inside (Arti), delivered as a Debian package and a `.tar.gz`, run once a day on a
server dedicated to it. Nodes test nothing: they receive lists already sorted.

French version: [README.fr.md](README.fr.md). Installing it: [INSTALL.md](INSTALL.md)
([INSTALL.fr.md](INSTALL.fr.md)). Requirements and how each one is checked:
[SPEC.md](SPEC.md) ([SPEC.fr.md](SPEC.fr.md)).

## A daily run

0. **Check** the account: the GitHub token is set and can write to the publication
   repository, the clock is right (5 minutes at most from GitHub's clock), the secret key
   of the lists is the one the nodes know (`[recommended] public_key`), and Tor
   connects. When a check fails, the run publishes nothing and says what to correct.
1. **Fetch** each bitchat app's list where the app downloads it (iOS:
   `relays/online_relays_gps.csv` of bitchat; Android: `nostr_relays.csv` of georelays),
   through Tor. A list the app would refuse (no relay, an iOS host at two places) is
   ignored and the previous one kept, as the app does.
2. **Test** one seventh of the relays (`rotation_days`), new or moved ones first, then
   those tested longest ago: every relay once a week, without flooding the hosts. The
   test is A6 of [geohash-relays](https://github.com/wvmscs/geohash-relays), run by
   [geohash-relays-net](https://github.com/wvmscs/geohash-relays-net): does the relay
   accept B2's connections (NIP-11 document; a kind 20000 test event only if
   `[check] probe = true`). Every relay's last verdict is kept in the working directory.
   **Measure** then how long these relays keep an event (section « Retention time »).
3. **Sort**: each app's list **without the relays that refuse B2**, every other line
   unchanged and in its order, and `manifest.json`. A node applies the app's rule (5
   nearest relays): where nothing was removed it chooses the app's relays and meets
   bitchat users; where a relay was removed it takes the next one, which keeps B2-B2
   going. A relay that no longer accepts B2 drops out by itself.
4. **Send** the files to the publication repository as one commit, with GitHub's API,
   when the manifest differs from the last one sent: online every day they change.
5. **Sign** (section `[recommended]`): the lists the project recommends (B2 relays,
   relays of the private messages, relays of a new permanent server) as NIP-51 relay sets,
   the Blossom servers as a BUD-03 server list, the channels proposed to the users as a
   NIP-51 simple groups list (kind 10009, `proposed-channels.json`), the call servers of
   the group calls as a « MoQ server list » of Nests (kind 10112, `call-servers.json`),
   and the manifest as a NIP-94 description (`geohash.json`), with the key of the lists
   (`B2_LISTS_SECRET`). An event is signed again only when it changes. The events go in
   the same commit (folder `[recommended] directory`) and on the relays of
   `[recommended] relays`, through Tor. Decision
   `docs/decisions/2026-11-29-recommended-lists.md`.

## Files published in `geohash/`

| File | Contents |
| --- | --- |
| `ios.csv`, `android.csv` | Each app's list without the relays that refuse B2 (one file per `[[source]]`). |
| `manifest.json` | Read first by a node: per list its SHA-256, when it last changed, relays kept and removed; the state of the tests. `schema` is 1. |
| `retention.json` | The retention time of the relays (section « Retention time »). Sent, and named by the manifest (platform `retention`), only with `[retention] publish = true`. |

How a node reads them (agreed with the node's side): read `manifest.json`, download a list
only when its SHA-256 changed, check it, keep the last valid copy, else use the embedded
list; through Tor when Tor is on, never falling back to a direct connection.

## Retention time

Each run also measures how long the relays keep an event of each class. A relay of the
geohash lists is measured when the scan tests it and A6 accepts it. A relay of the recommended lists is
measured at least once in `rotation_days` days: when its last witnesses are `rotation_days`
days old, even if it is in the geohash lists too.

| Class | Relays | Witness |
| --- | --- | --- |
| `ephemeral` (kinds 20000 to 29999) | Geohash lists, `b2_relays` | Kind 29420, no tag, empty content. When the relay refuses it: kind 20001 with `g` = the probe cell (open sea), empty content. |
| `1059` (NIP-59 envelope) | Geohash lists, `dm_relays`, `inbox_relays` | Kind 1059, `p` = the measure key, content encrypted for it (NIP-44). |
| `nip29` (kind 9 of a NIP-29 group) | `server_relays` | Kind 9 in the measurement group of the relay: closed, hidden, created once (kind 9007), never deleted. |

- The measure key is new at each scan of a relay. It signs the witnesses `ephemeral` and
  `1059`, and answers AUTH (NIP-42). It is not the key of the lists. It is kept in
  `retention-state.json` to read its witnesses again.
- The key of a measurement group is derived from the key of the lists (HKDF-SHA256,
  `info` = `geo-lists nip29 measure` followed by the relay's address). It is never written.
  Without the key of the lists, `nip29` is not measured.
- Witnesses of one scan have the same `created_at`. A witness is written with the proof of
  work of the relay's NIP-11 document, or of a refusal `pow:`, up to 26 bits.
- The scan asks for each witness again at its points (one request, REQ, for the points of
  the same time, one filter per witness: `kinds`, `authors`, `since` and `until` =
  `created_at` ± 60 s):

  | Class | During the run of the scan | At the runs of the following days |
  | --- | --- | --- |
  | `ephemeral` | 30 s, 1, 2, 4, 8, 15, 30, 60 min | 1 d, 7 d |
  | `1059`, `nip29` | 1 h | 1, 2, 4, 7, 14, 30, 60 d |

  A point is read at its age, never before; the measure waits for it within the run. A
  point missed (relay not reached, no answer) is passed over, and the value does not
  change. Two requests to the same relay are 30 s apart at least. The measure ends 65
  minutes after its start at most. The witnesses `nip29` have their own key for AUTH: they
  have their own request.
- Retention time of a witness: the last point at which the relay gave it back. Absent at
  the first point: 0. A refused witness, or a reading refused after AUTH: no value. The
  published value of a class is that of the newest finished witness (absent at a point,
  or its last point read); a newer witness replaces it as soon as it proves more. A
  witness whose last point was passed over can only raise the value.

`retention.json` (relays in address order; a relay without a point read, or a class
without a value, is absent; the same bytes while nothing changed):

```json
{
  "schema": 1,
  "generated_at": "2026-12-28T09:00:00Z",
  "relays": [
    { "url": "wss://nostr.hifish.org", "measured_at": "2026-12-28T08:10:00Z", "auth_read": false,
      "keep": { "1059": 2592000, "ephemeral": 240 } }
  ]
}
```

`keep` gives seconds; 0: the relay does not keep. `auth_read`: the relay asked for AUTH to
read. The file is written at each run, in `<state>/published/`. Set `[retention] publish`
to true only after a release of B2 whose `scripts/mk_install/geo-lists-refresh.sh (wvmscs/nodus-retis)`
accepts the entry.

## Catalogue of relays

geo-lists serves two needs. The geohash lists stay in phase with the bitchat apps: they
come only from the lists of the apps. The other uses (relays between B2 nodes, inboxes,
directories of inboxes, permanent servers) gain from knowing many more relays. With
`[catalogue] enabled = true`, each run also keeps a catalogue of relays for them, in
`<state>/catalogue.json`. Off by default.

| Source | What it brings |
| --- | --- |
| The geohash lists and `[recommended]` | The relays already known. |
| Relay lists of users (kind 10002, NIP-65) | The relays that users name, with the number of lists that name each. |
| Reports of monitors (kind 30166, NIP-66) | The relays that other monitors report. |

- The kinds 10002 and 30166 are read on `[catalogue] seeds`, through Tor. A source gives an
  address, never a verdict: every relay is tested before it is a candidate.
- The addresses come from strangers. Local and private addresses, a user name in the
  address, and addresses longer than 256 bytes are refused. Only the first 50 relays of one
  relay list, and 50 relays of the reports of one monitor, are kept. The catalogue holds
  20,000 relays at most; the relays of the geohash lists and of `[recommended]` always
  enter.
- The relays of the geohash lists keep their own test and its rotation (7 days), and are
  tested first; the catalogue copies their verdicts. The other relays are tested once in
  `[catalogue] rotation_days` days (30), within `limit_secs`: about 110 a run for 3,300
  relays. After 3 tests in a row without an answer, a relay is tested once in 90 days.
- For each relay: its sources, the dates of discovery, of the last test and of the last
  answer, its verdict, and from its NIP-11 document the NIPs, the software and its
  version, `auth`, `payment`, `writes`, `pow` and the message size.
- A relay that no source named for 90 days, and that does not answer, leaves the
  catalogue.
- The catalogue never changes `ios.csv`, `android.csv`, `manifest.json` nor the signed
  lists. A failure or the time limit of the catalogue never stops the lists.
- With the monitor on, the verdicts of the catalogue are published too, with the rotation
  of the catalogue.

### Candidates for each use

| Use | Required | Sorted by |
| --- | --- | --- |
| `b2-relays` | No payment, no restricted writes, messages of 64 KiB or more | Ephemeral events accepted, then retention `ephemeral` |
| `inbox-relays` | No payment, no restricted writes, NIP-42 | Retention `1059` |
| `directory-relays` | No payment, no restricted writes, reading without AUTH, directory test passed | Number of relay lists that name the relay |
| `server-relays` | NIP-29 | Retention `nip29` |

- A relay is a candidate only after its own test. A relay whose NIP-11 document
  does not give its message size is not a candidate of `b2-relays`. Ties: more relay lists
  first, then the address.
- `geo-lists candidates <use>` prints the candidates, best first. With `--why`, it also
  prints the relays left out, with the reason. It reads the working files only and changes
  no signed list.
- `[catalogue] measure` (0 by default, 20 at most): the best candidates of each use get
  the retention measure, on their rotation. It writes witnesses on the relays of other
  people. These relays are not in `retention.json` while no list names them.

### Directory test

The NIP-11 document does not reliably say whether a relay takes kind 10050. Only a real
test shows it. `[catalogue] directory_test` (0 by default) gives the number of the best
candidates of `directory-relays` that get this test, once in each rotation, through Tor:

1. Publish a kind 10050 event with a throwaway key.
2. Wait 5 seconds. Read the event again on a new connection that never answers AUTH.
3. Ask for its deletion (NIP-09, kind 5), signed by the same key. A relay can ignore
   this request.

| Answer of the relay | Result |
| --- | --- |
| Accepted, then read again | Passed |
| Kind refused | Failed |
| Accepted, but reading needs AUTH | Failed |
| Accepted, but not found | Failed |
| No connection or no answer | Unknown: tested again at the next rotation |

A relay not tested yet is shown as « not verified », after those that passed. The test
runs only with `geo-lists run` (never with `--no-push`).

### Automatic choice

`[catalogue] automatic` (empty by default) names the uses whose signed list geo-lists
completes by itself. Every node in `recommended` mode follows these lists, so the change
is slow and limited:

- The relays of `[recommended]` are always kept, first and in their order. The program
  only adds relays after them, up to `automatic_size` relays in all (8).
- Only a candidate that passed the real test of its use is added: a retention time
  measured (more than 0 for `inbox-relays` and `server-relays`), or the directory test
  for `directory-relays`.
- An added relay stays while it meets the requirements, even when a better one appears.
  It leaves when it no longer meets them, or after 3 tests in a row without an answer.
- At most one relay is added and one removed, for each list and each run.
- Each change is written in the journal with its reason
  (`automatic: inbox-relays: added wss://… (best candidate, keeps 172800 s)`).
- `automatic` accepts `b2-relays`, `inbox-relays`, `directory-relays` and
  `server-relays`. Any other name is a settings error, `dm-relays` and the geohash lists
  included. A use whose real test is at 0 (`measure`, or `directory_test` for
  `directory-relays`) is also a settings error.
- When a use leaves `automatic`, its list returns to the relays of `[recommended]` at the
  next run.

Turn it on only after a check of the candidates by hand (`geo-lists candidates <use>`).

## NIP-66 monitor

With `[monitor] enabled = true`, the last step of a run publishes the verdicts on Nostr,
as a relay monitor ([NIP-66](https://github.com/nostr-protocol/nips/blob/master/66.md)).
Other Nostr clients and monitors can read them. Off by default.

- One kind 30166 event for each relay tested in the run, when the verdict says something
  certain. `d` is the address with a final `/`; `n` is `tor` or `clearnet`; `R` gives the
  requirements `auth`, `payment`, `writes` and `pow` (`!` = not required); one `N` tag for
  each NIP of the NIP-11 document; `k` = `20000` or `!20000` only after a write test
  (`[check] probe = true`); `expiration` = the time of the test + 2 rotations. The date of
  the event is the time of the test. A relay without an answer, with a certificate or a
  redirection refused, or with a path in its address gives no event.
- The announcement (kind 10166: `frequency`, checks `c`), the profile (kind 0: `name` and
  `about`) and the relay list (kind 10002: `[monitor] relays`) of the monitor key. They are
  signed again only when they change, content included.
- The events go through Tor to `[monitor] relays`, at most `events_per_sec` a second to one
  relay. A refusal does not stop the next events. `rate-limited:` or no answer stops the
  relay for this run: the rest waits for the next run. `monitor-state.json` keeps what each
  relay accepted, and a verdict older than one rotation is not sent any more.
- The monitor key is `B2_MONITOR_SECRET=` in the token file, written by
  `geo-lists keygen --monitor`. It is not the key of the lists: geo-lists refuses the same
  key. No command prints it.
- A failure of the monitor (no key, every relay down) never stops the lists: the run stays
  `ok`, the journal says why, and the metrics show it.

## Program

| Command | Does |
| --- | --- |
| `geo-lists setup` | Prepares the account, without root: settings and token files when absent, the user services (written to `~/.local/share/systemd/user/`, pointing to the program wherever it is), enabled. The service starts only when every check passes. |
| `geo-lists check` | Does the checks of a run and prints one line for each (`ok` or `missing`, with what to correct). Publishes nothing. Exit status 1 when one fails. |
| `geo-lists serve` | A run every day at `[schedule] daily_at_utc` (the user service `geo-lists`). |
| `geo-lists run [--no-push]` | One run now (`geo-lists-now` service); `--no-push` keeps the lists in `<state>/published`, and writes no witness of the retention time. |
| `geo-lists status` | The state in a few lines: the run in progress, or a run that stopped before its end, last run and its outcome, last success, next run, failed checks, relays tested and not tested yet, retention times measured. Reads the working files only. |
| `geo-lists candidates <use> [--why]` | The candidates of the catalogue for a use, best first; with `--why`, also the relays left out and the reason. Reads the working files only. |
| `geo-lists settings` | Checks the settings, says where things are, and gives each setting with its source: `file` or `built-in`. |
| `geo-lists keygen` | Creates the key of the recommended lists (`B2_LISTS_SECRET=` in the token file) when there is none, prints its public key (`B2_LISTS_KEY` of the nodes) and writes it as `[recommended] public_key` when the settings have none. Never prints the secret key. |
| `geo-lists keygen --monitor` | Creates the key of the NIP-66 monitor (`B2_MONITOR_SECRET=` in the token file) when there is none, and prints its public key. Never prints the secret key. |
| `geo-lists --version` | The version and the commit of the sources. |

geo-lists is installed and runs in an ordinary account as a `systemd --user` service; nothing is installed or run as root (the `.deb` is extracted with `dpkg-deb -x … ~/.local` and refuses `apt install`).
Each setting has one source. Its default value is in the program; the settings file
([`package/geo-lists.toml`](package/geo-lists.toml), written as
`~/.config/b2/geo-lists.toml` by `setup`) shows it in a comment, and a line of the file
replaces it. A setting absent from the file takes the program's value, so an update needs
no change to the file. the GitHub token from `GH_TOKEN` in
the environment, else the line `GH_TOKEN=` of `~/.config/b2/geo-lists.env` (mode 600). Tor: inside the program, or a running Tor
(`[network] tor_socks`); lists and relays are never reached directly. GitHub's API is
reached directly.

## Operating

### Inputs

- The two upstream lists of `[[source]]`, where each bitchat app downloads them. A list
  the app would refuse is ignored; the previous copy stays.
- The relays of the union of these lists. Each run tests `ceil(n / rotation_days)` of
  them: new or moved relays first, then those tested longest ago. With `rotation_days =
  7`, every relay is tested once a week.
- The settings file and the token file. Nothing else is read.

### Data kept and updates

In `[paths] state` (default `~/.local/state/geo-lists`), written once a day:

| File | Contents | Updated |
| --- | --- | --- |
| `upstream/<source>.csv` | The last valid copy of each upstream list. | When the upstream list changes. |
| `state.json` | What the program remembers of each source. | Each run. |
| `union.csv` | The union of the lists. | Each run. |
| `health.json` | The last verdict on each relay of the union. | Each run, for the relays tested. |
| `catalogue.json` | The catalogue of relays (section « Catalogue of relays »). | Each run with the catalogue on. |
| `automatic.json` | The relays that the automatic choice added to each list. | Each run with `[catalogue] automatic` (not with `--no-push`). |
| `monitor-state.json` | The last announcement, profile and relay list of the monitor, and the date that each relay of `[monitor] relays` accepted for each event. A relay gone from the lists leaves it. | Each run with the monitor on. |
| `retention-state.json` | The witnesses of the retention time in progress, with their measure keys. | During each run: when the witnesses are written, then at each point read. A run that stops keeps its witnesses. |
| `published/` | The files sent: `ios.csv`, `android.csv`, `manifest.json`, and `retention.json` (sent with `[retention] publish = true`). | Each run. |
| `published-lists/` | The signed lists and `geohash.json`. A list left empty leaves the folder. | Each run. |
| `geo-lists.prom` | The state of the last run (Metrics). | Each run. |
| `last-run.txt` | The outcome of the last run: `ok`, or `failed:` and the error. | Each run. |
| `running.txt` | The run in progress: its process and its start. The run holds a lock on it, which the kernel releases when the process ends. A second run does not start while the lock is held. | Emptied at the end of the run. |
| `tor/` | The state of the Tor client inside the program. | By Tor. |

The publication repository receives one commit on the days the lists change.

### Metrics

geo-lists has no network listener. At the end of each run, refused or not, it writes the
file `<state>/geo-lists.prom`, in the Prometheus text format. The file is written to a
temporary file, then renamed: it is never read half written. The agent of the supervision
reads it as a file target (`url = "file:<absolute path>"`, list `geo-lists`).

| Metric | Meaning |
| --- | --- |
| `geo_lists_build_info{version,commit}` | 1; the version and the commit of the program. |
| `geo_lists_last_run_timestamp_seconds` | Time of the last run. |
| `geo_lists_last_success_timestamp_seconds` | Time of the last run that sent the lists, or found them already sent. Kept from run to run. |
| `geo_lists_check_ok{check}` | 1 or 0 for each check: `token`, `push`, `clock`, `key`, `tor`. |
| `geo_lists_source_relays{source}` | Relays read from each list. |
| `geo_lists_published_relays{source}`, `geo_lists_removed_relays{source}` | Relays published and left out, for each list. |
| `geo_lists_relays_accepted`, `geo_lists_relays_total` | Relays that accepted the signed lists, of those of `[recommended] relays`. |
| `geo_lists_last_run_ok` | 1 when the last run ended without an error, else 0. |
| `geo_lists_union_relays{state}` | Relays of the union of the geohash lists, by last verdict: `usable`, `refused`, `unknown` (no answer), `untested` (not tested yet). |
| `geo_lists_retention_relays` | Relays in `retention.json`. |
| `geo_lists_retention_known{class}` | Relays with a retention time, for each class: `ephemeral`, `1059`, `nip29`. |
| `geo_lists_retention_zero{class}` | Relays that keep nothing (retention time 0), for each class. |
| `geo_lists_retention_witnesses` | Witnesses of the retention time that still follow points. |
| `geo_lists_catalogue_relays{state}` | Relays of the catalogue, by last verdict: `usable`, `refused`, `unknown` (no answer), `untested`. Absent when the catalogue is off. |
| `geo_lists_monitor_events{outcome}` | Events of the monitor in the last run: `accepted`, `refused`, `waiting` (for the next run). Absent when the monitor is off. |
| `geo_lists_monitor_relays`, `geo_lists_monitor_relays_reached` | Relays of `[monitor] relays`, and those that answered or had nothing to receive. 0 reached: the monitor failed (the journal says why). Absent when the monitor is off. |

The supervision alerts when the last success is older than 26 hours, when the last run
failed, or when a check is 0. Every metric is a gauge.

The journal (`journalctl --user -u geo-lists`, or `-u geo-lists-now` for a run started by
hand) gives the details of each run: the relays tested and their verdicts, the commit
sent, or the error (`run refused:`, `run failed:`, `run skipped:`).

### Manual

This README, [INSTALL.md](INSTALL.md), `geo-lists --help`, and the man page
[`docs/man/geo-lists.md`](docs/man/geo-lists.md) (`man geo-lists` once installed).

### Data management

- Retention: each file holds only the last state. A relay gone from the union leaves
  `health.json` at the next run. A relay gone from every list leaves
  `retention-state.json` and `retention.json` at the next run; a witness that can no
  longer change a value leaves `retention-state.json`. Nothing grows from day to day, except Tor's cache, which
  Tor manages itself.
- Purge: stop the service and delete the state directory. The next run starts again from
  the upstream lists and tests a seventh of the relays.
- Deduplication: the union holds each relay once, by its address.
- Formats: CSV (the apps' format), JSON (`manifest.json` schema 1, `health.json`),
  signed Nostr events (NIP-51, BUD-03, NIP-94).

### Recommendations and estimates

Estimates from the code. The state file then gives the real counts of each run:

- Disk: a few hundred kB for the lists and verdicts, plus the Tor cache (some MB).
- Network: once a day, two lists of some tens of kB, the NIP-11 document of about
  50 relays (a seventh of about 350), one GitHub commit on the days the lists change, and
  the signed lists on two relays. For the retention time, each relay measured gets 2
  witnesses a week (3 for a server relay, 1 more when the presence replaces T) and 20
  requests at most. Everything except GitHub goes through Tor.
- Time: the measure adds up to 65 minutes to a run.
- Processor and memory: the Tor client dominates while it starts. Between runs the
  service only waits.
- Run it on a small server with a stable clock, in an ordinary account. A test run never
  sends: `geo-lists run --no-push`.

## Building and testing

`package/build.sh` builds the packages: a static program (`cargo zigbuild`, musl, x86_64
and aarch64), each as a `.deb` and a `.tar.gz`, with the man pages and `SHA256SUMS`. It
refuses to run as root, checks the versions of zig and cargo-zigbuild written in the
script, runs `cargo test --locked` first, and checks that each program is statically
linked. The version of Rust is pinned in [`rust-toolchain.toml`](rust-toolchain.toml).

`cargo test` (offline): settings and their built-in values, the addresses of the apps'
lists against the apps' code (`tests/upstream/apps.toml`), the apps' rules, the part tested
by each run, the removal of refused relays, an unchanged manifest, the GitHub commit
against a fake server, the signed files and `geohash.json`, the state file, the checks of
the key and the clock, no direct connection built into the program, the files and services of `setup`, an update of an older account,
and the secret that no command prints. The tests of `crates/b2-lists` in
wvmscs/nodus-retis read a copy of the signed files of `tests/signed/`, with the nodes' own
checks. After a change of their format: `GEO_LISTS_WRITE_FIXTURES=1 cargo test`, then copy
`tests/signed/` there. `tests/data/` holds copies of the lists built into B2. The man pages
need `nodus-man` (a crate of wvmscs/nodus-retis) in the `PATH`. Publication: [PUBLISHING.md](PUBLISHING.md).
