<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Keeps up to date the geohash relay lists that B2 nodes read from the public repository
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (directory `geohash/`),
beyond the copies built into `b2` (`crates/b2-geohash/lists/`, refreshed from them before
each release by `scripts/mk_install/geo-lists-refresh.sh`). One static program with Tor
inside (Arti), delivered as a Debian package and a `.tar.gz`, run once a day by the
owner's server. Nodes test nothing: they receive lists already sorted.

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
   when the manifest differs from the last one sent (online every day they change).
5. **Sign** (section `[recommended]`): the lists the project recommends (B2 relays,
   relays of the private messages, relays of a new permanent server) as NIP-51 relay sets,
   the Blossom servers as a BUD-03 server list,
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

## Building and testing (the lab only)

the build of the lab:
builds the packages (`package/build.sh`: `cargo zigbuild`, musl, x86_64 and aarch64; `.deb`
and `.tar.gz`; `SHA256SUMS`) and runs the program once on the lab without sending.
`geo-lists,release` also puts the packages in a draft release of this repository for the
owner. the lab never runs the production.

`cargo test` (offline): settings, the apps' rules, the part tested by each run, the removal
of refused relays, an unchanged manifest, the GitHub commit against a fake server, the files and services of `setup`.
