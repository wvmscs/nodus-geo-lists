<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Keeps up to date the geohash relay lists that B2 nodes read from the public repository
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (directory `geohash/`),
instead of the copies frozen in `crates/b2-geohash/lists/`. It runs on the lab only, once a
day, through Tor. Nodes test nothing: they receive lists already sorted.

French version: [README.fr.md](README.fr.md).

## What a daily run does

1. **Fetch**: downloads each bitchat app's list where the app downloads it (iOS:
   `relays/online_relays_gps.csv` of bitchat; Android: `nostr_relays.csv` of georelays).
   A list the app would refuse (no relay, an iOS host at two places) is ignored and the
   previous one kept, as the app does.
2. **Test**: tests **one seventh** of the relays (`rotation_days`), those that are new
   or moved first, then those tested longest ago: every relay once a week, without
   flooding the hosts. The test is A6 of [geohash-relays](https://github.com/wvmscs/geohash-relays)
   run by [geohash-relays-net](https://github.com/wvmscs/geohash-relays-net): does the relay
   accept B2's connections (NIP-11 document: R1, R2, R5 to R9 refuse; a kind 20000 test
   event only if `[check] probe = true`). Every relay's last verdict is kept on the lab.
3. **Publish**: writes each app's list **without the relays that refuse B2**, every other
   line unchanged and in its order, and `manifest.json`. A node applies the app's rule
   (5 nearest relays) to it: where nothing was removed it chooses exactly the app's
   relays, so it meets bitchat users; where a relay was removed it takes the next one,
   which keeps B2-B2 traffic going. A relay that no longer accepts B2 thus drops out by
   itself. The raw lists are not published: a relay that refuses B2 is of no use to a
   node, even to reach bitchat users.
4. **Send**: when a file changed, `scripts/geo-lists/run.sh` pushes it to nodusretis-org
   (`[publish] mode = "direct"`) or proposes it as one pull request (`"pr"`).

## Files published in `geohash/`

| File | Contents |
| --- | --- |
| `ios.csv`, `android.csv` | Each app's list without the relays that refuse B2 (one file per `[[source]]`, named after it). |
| `manifest.json` | Read first by a node: per list its SHA-256, when it last changed, relays kept and removed; the state of the tests. `schema` is 1. |

A run that finds nothing new changes nothing.

How a node reads them (agreed with the node's side): read `manifest.json` (address in the
node's settings), download a list only when its SHA-256 changed, check it, keep the last
valid copy, else use the embedded list; through Tor when Tor is on, never falling back to
a direct connection.

## Settings and setup

Nothing is written in the code: sources, Tor address, working directory, test,
publication and time are in `~/.config/b2/geo-lists.toml`, created from
[`geo-lists.example.toml`](geo-lists.example.toml) at the first run. The GitHub token is
the one the lab already has for its other tasks (`~/.config/b2/veille.env`); it must be able
to write to nodusretis-org.

Setup, from the cloud or anywhere, with no command on the lab: start the build of the lab
(daily timer, then a first run) (daily timer, then a first run) or `geo-lists`
(one run now).

## Tests

`cargo test` (offline): settings, the apps' rules on small lists, the union on the lists
embedded in `b2-geohash`, the part tested by each run, the removal of refused relays, an
unchanged manifest.
