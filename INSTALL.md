<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installing geo-lists on the server

geo-lists keeps up to date, once a day, the geohash relay lists that B2 nodes read. It
fetches the bitchat lists, tests a seventh of the relays, removes those that refuse B2
and puts the lists on nodusretis-org. Tor is inside the program: nothing else to install.

It runs in an ordinary account (here `geolist`) as a user service (`systemd --user`).
Nothing runs as root. Settings, token and working files are in that account.

French version (reference for the owner): [INSTALL.fr.md](INSTALL.fr.md).

## Needed

- A Linux server with systemd (Debian, Ubuntu…), x86_64 (`amd64`) or 64-bit ARM
  (`arm64`): `dpkg --print-architecture` tells which.
- An ordinary account for geo-lists, e.g. `geolist`.
- A GitHub token for this server: https://github.com/settings/personal-access-tokens,
  repository `wvmscs/nodusretis-org` only, **Contents: Read and write**.

## Installing

1. Put the program in place, either:
   - **Debian package**: puts the program in `/usr/bin` and the services in
     `/usr/lib/systemd/user`; the only step that needs root, as for any package:
     `sudo apt install ./geo-lists_*_amd64.deb`
   - **no root at all**: the `.tar.gz`, in the `geolist` account:
     ```sh
     tar xzf geo-lists-*-linux-amd64.tar.gz
     mkdir -p ~/.local/bin && install -m 755 geo-lists-*/geo-lists ~/.local/bin/
     ```
     (then run `~/.local/bin/geo-lists` instead of `geo-lists`).
2. In the `geolist` account: `geo-lists setup`. It creates `~/.config/b2/geo-lists.toml`
   (settings) and `~/.config/b2/geo-lists.env` (token, readable by the account only), then
   enables and starts the `geo-lists` service.
3. `nano ~/.config/b2/geo-lists.env`: complete the line `GH_TOKEN=`. The program reads
   this file at each run: no restart needed.
4. So that the service runs without an open session (and after a reboot), once, by the
   administrator: `sudo loginctl enable-linger geolist`.

The run takes place every day at 05:10 UTC.

## Checking

- One run now: `systemctl --user start geo-lists-now` (a few minutes: Tor starts, then
  the relays are tested); its messages: `journalctl --user -u geo-lists-now`. The last
  line says « sent to wvmscs/nodusretis-org », or « already sent » when nothing changed.
- The daily service: `systemctl --user status geo-lists`, `journalctl --user -u geo-lists`.
- Where things are: `geo-lists settings`.

## Settings

Everything is in `~/.config/b2/geo-lists.toml`, commented, read again before each run;
after changing the time: `systemctl --user restart geo-lists`. An update of the program
leaves the settings and the token alone.

## Updating

Install the new package (or replace `~/.local/bin/geo-lists`), then in the `geolist`
account: `geo-lists setup` (keeps settings and token, restarts the service).

## Uninstalling

In the `geolist` account: `systemctl --user disable --now geo-lists`, then
`sudo apt remove geo-lists` (or delete `~/.local/bin/geo-lists` and
`~/.config/systemd/user/geo-lists*.service`). Settings, token and working files stay in
`~/.config/b2/` and `~/.local/state/geo-lists/`; delete them by hand if no longer wanted.
