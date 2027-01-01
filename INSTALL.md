<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installing geo-lists on the server

geo-lists keeps up to date, once a day, the geohash relay lists that B2 nodes read. It
fetches the bitchat lists, tests a seventh of the relays, removes those that refuse B2
and puts the lists on nodusretis-org. Tor is inside the program: nothing else to install.

It runs in an ordinary account (here `geolist`) as a user service (`systemd --user`).
Nothing is installed or run as root. Settings, token, key and working files are in that
account.

French version: [INSTALL.fr.md](INSTALL.fr.md).

## Needed

- A Linux server with systemd (Debian, Ubuntu…), x86_64 (`amd64`) or 64-bit ARM
  (`arm64`): `dpkg --print-architecture` tells which.
- An ordinary account for geo-lists, e.g. `geolist`.
- A GitHub token for this server: https://github.com/settings/personal-access-tokens,
  repository `wvmscs/nodusretis-org` only, **Contents: Read and write**.
- The secret key of the lists: the copy kept offline. The settings already carry its
  public key, the one the nodes know.

## Installing (all in the `geolist` account)

| Step | Command | Result |
| --- | --- | --- |
| 1. Download and check | From the release `geo-lists-<version>` of https://github.com/wvmscs/nodusretis-org/releases, download `geo-lists_<version>_amd64.deb` and `SHA256SUMS.asc`. In their folder: `sha256sum -c --ignore-missing SHA256SUMS.asc`. To check the signature too: `gpg --verify SHA256SUMS.asc`, after importing the key `signer.pub.asc` of the repository. | `OK` |
| 2. Extract it | `dpkg-deb -x geo-lists_<version>_amd64.deb ~/.local` | `~/.local/bin/geo-lists --version` prints the version and the commit. The package refuses `apt install` and `dpkg -i`. |
| 3. Prepare the account | `~/.local/bin/geo-lists setup` | It writes `~/.config/b2/geo-lists.toml` (settings), `~/.config/b2/geo-lists.env` (token and key, readable by the account only) and the services. It enables the service, but starts it only when every check passes, and it lists what is missing. |
| 4. Token | Edit the line `GH_TOKEN=` of `~/.config/b2/geo-lists.env` | — |
| 5. Key | Put back the line `B2_LISTS_SECRET=` of the offline copy in `~/.config/b2/geo-lists.env`. A new project only: remove the line `public_key` of `geo-lists.toml`, then `~/.local/bin/geo-lists keygen`. | `keygen` writes the secret key in `geo-lists.env` and its public key in `geo-lists.toml`. A new public key goes in `B2_LISTS_KEY` of the nodes. |
| 6. Check | `~/.local/bin/geo-lists check` | One line per check: `ok`, or `missing` with what to correct (token, write access, clock, key, Tor). |
| 7. Start | `systemctl --user restart geo-lists` | `systemctl --user status geo-lists`: `active`. |
| 8. Without an open session | `loginctl enable-linger geolist` (the server's administrator, once) | The service runs after a reboot. |
| 9. Supervision | In the settings of the supervision agent of this account, add a target: `job = "geo-lists"`, `url = "file:<path>"`, `list = "geo-lists"`, where `<path>` is the output of `echo "$HOME/.local/state/geo-lists/geo-lists.prom"` | The supervision alerts after 26 hours without a publication, or when a check fails. This needs the version of the agent that reads files. |

Log in to the account directly (ssh), not with `su`: the user service needs the account's
session. Without the Debian package, the `.tar.gz` does the same: extract it, copy
`geo-lists` to `~/.local/bin/` and the folder `man` to `~/.local/share/man`, then step 3.

The run takes place every day at 05:10 UTC.

## Checking

- The checks, without a run: `~/.local/bin/geo-lists check`.
- One run now: `systemctl --user start geo-lists-now` (a few minutes: Tor starts, then
  the relays are tested); its messages: `journalctl --user -u geo-lists-now`. The last
  line says « sent to wvmscs/nodusretis-org », or « already sent » when nothing changed.
- The daily service: `systemctl --user status geo-lists`, `journalctl --user -u geo-lists`.
- The state in a few lines: `~/.local/bin/geo-lists status`.
- The settings, and where each value comes from: `~/.local/bin/geo-lists settings`.
- The manual: `man geo-lists`.

## Settings

Everything is in `~/.config/b2/geo-lists.toml`, read again before each run. A line that
starts with `#` shows the program's value. Remove the `#` and give a value to choose your
own. After changing the time of the run: `systemctl --user restart geo-lists`.

## Updating

What changes in version 0.7.1:

| Item | Change | Action |
| --- | --- | --- |
| The program and the manual | Replaced. | Step 2 |
| `geo-lists.toml`: `[recommended] call_servers` | New, empty by default: the call servers of the group calls. Each server is a pair: the address of its MoQ router, then the address of its access service (both `https://`). Given: `call-servers.json` (kind 10112) is signed and sent with the other lists. | To publish: remove the `#` of `#call_servers = []` and give the servers, e.g. `call_servers = [["https://call.example.org:4443", "https://relay.example.org/auth"]]`. |

What changes in version 0.7.0:

| Item | Change | Action |
| --- | --- | --- |
| The program and the manual | Replaced. New command `geo-lists candidates <use>`. | Step 2 |
| `geo-lists.toml`: `[monitor]` | New, off by default: publishes the verdicts on Nostr (NIP-66). | None. To turn it on: section « NIP-66 monitor and catalogue ». |
| `geo-lists.toml`: `[catalogue]` | New, off by default: a catalogue of relays beyond the lists of the apps. `measure`, `directory_test` at 0 and `automatic` empty: nothing is written on the relays of other people and no signed list changes. | None. To turn it on: section « NIP-66 monitor and catalogue ». |
| `geo-lists.env` | New line `B2_MONITOR_SECRET=`, only with the monitor on. | None |
| Working files | New, only with these sections on: `catalogue.json`, `monitor-state.json`, `automatic.json`. | None |
| `geo-lists.prom` | New metrics, only with these sections on. | None |

What changes in version 0.6.2:

| Item | Change | Action |
| --- | --- | --- |
| The program and the manual | Replaced. The witnesses of the retention time are saved during the run: a run that stops keeps them. `geo-lists status` gives the run in progress. One run at a time. A relay of the recommended lists that is also in a geohash list is measured at the next run, then at least every `rotation_days` days. | Step 2 |
| Working files | New: `running.txt`, during a run. | None |

What changes in version 0.6.1:

| Item | Change | Action |
| --- | --- | --- |
| The program and the manual | Replaced. New command `geo-lists status`. | Step 2 |
| `geo-lists.prom` | New metrics: outcome of the last run, relays by verdict, retention times. | None |
| Working files | New: `last-run.txt`. | None |
| Supervision agent | Sends the new metrics from version 0.3.0. An older agent drops them. | Update the agent to 0.3.0 |

What changes in version 0.6.0:

| Item | Change | Action |
| --- | --- | --- |
| The program and the manual | Replaced | Step 2 |
| The services | Written again | Step 3 |
| A run | Also measures how long the relays keep an event (`retention.json`, README « Retention time »). A run lasts up to 65 minutes more. | None |
| `geo-lists.toml`: `[retention] publish` | New, false by default: `retention.json` is written in the working files, but not sent. | None. Set it to true only when the owner asks. |
| Working files | New: `retention-state.json`. | None |
| `geo-lists.toml`: other settings, `geo-lists.env`, supervision | Unchanged. An absent setting takes the program's value. | None |

From a version older than 0.5.0, also add in the section `[recommended]` the line
`inbox_relays = ["wss://relay001.nodusretis.org", "wss://relay002.nodusretis.org"]`.
From a version older than 0.4.0, also add the line `[recommended] public_key` that
`geo-lists check` prints, and add the supervision target (step 9).

Then: step 1, step 2, `~/.local/bin/geo-lists setup` (it keeps the settings, the token, the
key and the working files, and starts the service again when every check passes), then
`~/.local/bin/geo-lists check`. For one run now: `systemctl --user start geo-lists-now`.

## NIP-66 monitor and catalogue

Both are off after the update. Turn them on in this order, one section at a time. Each
change is read at the next run.

| Step | Command | Result |
| --- | --- | --- |
| 1. Monitor key | `~/.local/bin/geo-lists keygen --monitor` | It writes `B2_MONITOR_SECRET=` in `~/.config/b2/geo-lists.env` and prints the public key of the monitor. It is not the key of the lists. |
| 2. Monitor | In `~/.config/b2/geo-lists.toml`, section `[monitor]`: `enabled = true` and `relays = ["wss://relay001.nodusretis.org", "wss://relay002.nodusretis.org"]` | After the next run, `journalctl --user -u geo-lists` shows a line `monitor:`. |
| 3. Catalogue | Section `[catalogue]`: `enabled = true` | After the next run, `~/.local/bin/geo-lists candidates inbox-relays --why` lists the candidates and the relays left out. |
| 4. Measures | Section `[catalogue]`: `measure = 20`, then `directory_test = 20` | These write events on the relays of other people. Read `geo-lists candidates <use>` again after a rotation (30 days). |
| 5. Automatic choice | Section `[catalogue]`: `automatic = ["inbox-relays"]`, only after a check of the candidates by hand | Each change of a list is a line `automatic:` in the journal. Back to the settings: `automatic = []`. |

## Key of the lists

- Backup: keep an offline copy of the line `B2_LISTS_SECRET=` of
  `~/.config/b2/geo-lists.env`. Nothing copies it automatically.
- New server: install (steps 1 to 4), copy `geo-lists.toml`, `geo-lists.env` and
  `~/.local/state/geo-lists/` from the old server, then step 6. Without the right key,
  geo-lists refuses to start: it never publishes under another key by mistake.
- Lost or stolen key: the nodes keep their last lists. A new key reaches them only with a
  version of B2 that carries the new `B2_LISTS_KEY`.
- Expired token: the run is refused and the supervision alerts. Replace the line
  `GH_TOKEN=`; no restart is needed.

## Uninstalling

```sh
systemctl --user disable --now geo-lists
rm ~/.local/bin/geo-lists ~/.local/share/systemd/user/geo-lists*.service
rm -r ~/.local/share/doc/geo-lists ~/.local/share/man/man1/geo-lists.1 ~/.local/share/man/fr/man1/geo-lists.1
```

Settings, token, key and working files stay in `~/.config/b2/` and
`~/.local/state/geo-lists/`; delete them by hand if no longer wanted. The nodes keep their
last lists without a time limit.
