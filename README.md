<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Prepares the geohash relay lists that B2 nodes read from the public repository
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (directory `geohash/`),
instead of the copies frozen in `crates/b2-geohash/lists/`. It runs on the lab only, through
Tor, and never publishes anything itself: every change is a pull request the owner merges.

French version: [README.fr.md](README.fr.md).

## What it does

| Step | Command | Result |
| --- | --- | --- |
| Fetch | `geo-lists fetch --out <dir>` | Downloads each app's list (iOS: `relays/online_relays_gps.csv` of bitchat; Android: `nostr_relays.csv` of georelays) and keeps it **byte for byte** when the app would take it; else keeps the previous copy, as the app does (no relay, or an iOS host at two places). Writes `union.csv` and `manifest.json`. |
| Check | `geo-lists check --out <dir>` | Checks **1/`rotation_days` of the union** (7 by default): relays that are new or moved first, then those checked longest ago, so that each relay is checked once a week with one run a day and the hosts are not flooded. A6 of geohash-relays: NIP-11 document (R1, R2, R5 to R9 refuse; R8, R11, R13 warn), and one kind 20000 test event per relay only when `[check] probe = true`. Updates `health.json`, which keeps every relay's last verdict. |
| Setting | `geo-lists get <section.key>` | Prints one setting, for the scripts. |

The apps' lists are never changed: a B2 node must choose the same 5 relays as the apps for
a cell, or B2 and bitchat users do not meet. `union.csv` is B2's own list: one entry per
server (geohash-relays' `normalize_url`). The lists are never filtered: the verdicts of
`health.json` let a node skip a relay that refuses B2 and take the next one in distance
order for B2-B2 traffic (A0 of geohash-relays: failed relays replaced by the next), even
though bitchat users are not reached through that extra relay. A relay that no longer
accepts connections thus drops out of B2's choice by itself.

Reused code: [geohash-relays](https://github.com/wvmscs/geohash-relays) (the apps' rules,
A6) and [geohash-relays-net](https://github.com/wvmscs/geohash-relays-net) (download and
A6 run through Tor, feature `console`: never a direct connection).

## Files published in `geohash/`

| File | Contents |
| --- | --- |
| `ios.csv`, `android.csv` | The apps' lists, byte for byte (one file per `[[source]]`, named after it). |
| `union.csv` | One relay per server over every list, the apps' format (`Relay URL,Latitude,Longitude`). |
| `health.json` | The last verdict of each relay of the union: `usable`, `refused` (with the requirements it fails) or `unknown` (no answer), with its date. |
| `manifest.json` | Read first by a node: for each file its SHA-256 and when it last changed, the counts, and the check summary (`unchecked`: relays not checked yet). `schema` is 1. |

A run that finds nothing new writes the same bytes: no pull request.

How a node reads them (agreed with the node's side): read `manifest.json` (address in the
node's settings), download a file only when its SHA-256 changed, check the SHA-256, refuse
an invalid iOS list as the app does, keep the last valid copy, else use the embedded list;
through Tor when Tor is on, never falling back to a direct connection.

## Settings

Nothing is written in the code: sources, Tor address, check (part per run, probe), publication
repository and times are in `~/.config/b2/geo-lists.toml` (`B2_GEO_LISTS_CONFIG`), a copy
of [`geo-lists.example.toml`](geo-lists.example.toml). The GitHub token is in
`~/.config/b2/geo-lists.env` (`GH_TOKEN=`, fine-grained, the publication repository only:
Contents and Pull requests, read and write), outside any repository.

## On the lab

```sh
# once: settings and token
cp tools/geo-lists/geo-lists.example.toml ~/.config/b2/geo-lists.toml
printf 'GH_TOKEN=%s\n' '<token>' > ~/.config/b2/geo-lists.env && chmod 600 ~/.config/b2/geo-lists.env

# by hand
bash scripts/geo-lists/run.sh fetch     # lists, union, manifest
bash scripts/geo-lists/run.sh check     # relay check

# or on a schedule ([schedule] of the settings): two systemd user timers
bash scripts/geo-lists/install.sh
```

`run.sh` works in a clone of the publication repository (`~/.cache/b2/geo-lists/`), on the
branch `geohash/update`. When files changed, it commits them and opens one pull request,
or adds to the one still open. Merging it publishes the lists. Tor must answer at
`[network] tor_socks` (the `arti-proxy` unit of the lab).

## Tests

`cargo test` (offline): settings, the apps' rules on small lists, the union on the lists
embedded in `b2-geohash`, the part checked by each run, an unchanged manifest.
