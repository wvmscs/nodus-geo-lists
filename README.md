<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Keeps up to date the geohash relay lists that B2 nodes read from the public repository
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (directory `geohash/`),
beyond the copies built into `b2` (`crates/b2-geohash/lists/`, refreshed from them before
each release by `scripts/mk_install/geo-lists-refresh.sh`). One static program with Tor
inside (Arti), delivered as a Debian package and a `.tar.gz`, run once a day on a
server dedicated to it. Nodes test nothing: they receive lists already sorted.

French version: [README.fr.md](README.fr.md). Installing it: [INSTALL.fr.md](INSTALL.fr.md)
([INSTALL.md](INSTALL.md)).

## A daily run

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
   NIP-51 simple groups list (kind 10009, `proposed-channels.json`),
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

How a node reads them (agreed with the node's side): read `manifest.json`, download a list
only when its SHA-256 changed, check it, keep the last valid copy, else use the embedded
list; through Tor when Tor is on, never falling back to a direct connection.

## Program

| Command | Does |
| --- | --- |
| `geo-lists setup` | Prepares the account, without root: settings and token files when absent, the user services (written to `~/.local/share/systemd/user/`, pointing to the program wherever it is), then `systemctl --user` enable and restart of `geo-lists`. |
| `geo-lists serve` | A run every day at `[schedule] daily_at_utc` (the user service `geo-lists`). |
| `geo-lists run [--no-push]` | One run now (`geo-lists-now` service); `--no-push` keeps the lists in `<state>/published`. |
| `geo-lists settings` | Checks the settings and says where things are. |
| `geo-lists keygen` | Creates the key of the recommended lists (`B2_LISTS_SECRET=` in the token file) when there is none, and prints its public key: `B2_LISTS_KEY` of the nodes. Never prints the secret key. |

geo-lists is installed and runs in an ordinary account as a `systemd --user` service; nothing is installed or run as root (the `.deb` is extracted with `dpkg-deb -x … ~/.local` and refuses `apt install`).
Everything comes from the settings file ([`package/geo-lists.toml`](package/geo-lists.toml),
written as `~/.config/b2/geo-lists.toml` by `setup`); the GitHub token from `GH_TOKEN` in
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
| `published/` | The files sent: `ios.csv`, `android.csv`, `manifest.json`, the signed lists. | Each run. |
| `tor/` | The state of the Tor client inside the program. | By Tor. |

The publication repository receives one commit on the days the lists change.

### Metrics

None. Reason: geo-lists has no network listener. The service (`geo-lists serve`) sleeps
until the daily run, does one run, and sleeps again. A metrics endpoint would open a port
on the publication server for one run a day.

The result of each run is in the journal (`journalctl --user -u geo-lists`, or
`-u geo-lists-now` for a run started by hand). Each run writes:

- the relays read from each list (`ios: N relays`, `android: N relays`) and their union;
- the relays tested that day and the verdicts (`usable`, `refused`, `no answer`,
  `not tested yet`);
- the relays published and left out for each list;
- the recommended lists: signed, or not signed because there is no key yet;
- the relays that accepted the signed lists (`on N of M relay(s)`);
- the commit sent to the publication repository, or `already sent`;
- an error, with `run failed:` or `run skipped:`.

The verdict on each relay is also kept in `health.json`, in the working files
(`geo-lists settings` shows where).

Planned, when the supervision reads it: an optional text file in the Prometheus text
format, written at the end of each run (date of the last run and of the last success,
counts above). No port.

### Manual

This README, [INSTALL.md](INSTALL.md), `geo-lists --help`, and the man page
[`docs/man/geo-lists.md`](docs/man/geo-lists.md) (`man geo-lists` once installed).

### Data management

- Retention: each file holds only the last state. A relay gone from the union leaves
  `health.json` at the next run. Nothing grows from day to day, except Tor's cache, which
  Tor manages itself.
- Purge: stop the service and delete the state directory. The next run starts again from
  the upstream lists and tests a seventh of the relays.
- Deduplication: the union holds each relay once, by its address.
- Formats: CSV (the apps' format), JSON (`manifest.json` schema 1, `health.json`),
  signed Nostr events (NIP-51, BUD-03, NIP-94).

### Recommendations and estimates

Estimates from the code, not measured yet:

- Disk: a few hundred kB for the lists and verdicts, plus the Tor cache (some MB).
- Network: once a day, two lists of some tens of kB, the NIP-11 document of about
  50 relays (a seventh of about 350), one GitHub commit on the days the lists change, and
  the signed lists on two relays. Everything except GitHub goes through Tor.
- Processor and memory: the Tor client dominates while it starts. Between runs the
  service only waits.
- Run it on a small server with a stable clock, in an ordinary account. A test run never
  sends: `geo-lists run --no-push`.

## Building and testing

`package/build.sh` builds the packages (`cargo zigbuild`, musl, x86_64 and aarch64; `.deb`
and `.tar.gz`; `SHA256SUMS`).

`cargo test` (offline): settings, the apps' rules, the part tested by each run, the removal
of refused relays, an unchanged manifest, the GitHub commit against a fake server, the files and services of `setup`.
