<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installing geo-lists on the server

geo-lists keeps up to date, once a day, the geohash relay lists that B2 nodes read. It
fetches the bitchat lists, tests a seventh of the relays, removes those that refuse B2
and puts the lists on nodusretis-org. Tor is inside the program: nothing else to install.

It runs in an ordinary account (here `geolist`) as a user service (`systemd --user`).
Nothing is installed or run as root. Settings, token and working files are in that account.

French version (reference for the owner): [INSTALL.fr.md](INSTALL.fr.md).

## Needed

- A Linux server with systemd (Debian, Ubuntu…), x86_64 (`amd64`) or 64-bit ARM
  (`arm64`): `dpkg --print-architecture` tells which.
- An ordinary account for geo-lists, e.g. `geolist`.
- A GitHub token for this server: https://github.com/settings/personal-access-tokens,
  repository `wvmscs/nodusretis-org` only, **Contents: Read and write**.

## Installing (all in the `geolist` account, no command as root)

1. Extract the package in the account: `dpkg-deb -x geo-lists_*_amd64.deb ~/.local`.
   The program lands in `~/.local/bin/geo-lists`. (The package refuses `apt install` and
   `dpkg -i`: it is never installed as root.)
2. `~/.local/bin/geo-lists setup`: creates `~/.config/b2/geo-lists.toml` (settings),
   `~/.config/b2/geo-lists.env` (token, readable by the account only) and the services in
   `~/.local/share/systemd/user/`, then enables and starts the `geo-lists` service. Log in
   to the account directly (ssh), not with `su`: the user service needs the account's
   session.
3. `nano ~/.config/b2/geo-lists.env`: complete the line `GH_TOKEN=`. The program reads
   this file at each run: no restart needed.
4. So that the service runs without an open session and after a reboot, once:
   `loginctl enable-linger geolist` (done by the owner).

Without the Debian package, the `.tar.gz` does the same: extract, copy `geo-lists` to
`~/.local/bin/`, then step 2.

The run takes place every day at 05:10 UTC.

## Checking

- One run now: `systemctl --user start geo-lists-now` (a few minutes: Tor starts, then
  the relays are tested); its messages: `journalctl --user -u geo-lists-now`. The last
  line says « sent to wvmscs/nodusretis-org », or « already sent » when nothing changed.
- The daily service: `systemctl --user status geo-lists`, `journalctl --user -u geo-lists`.
- Where things are: `~/.local/bin/geo-lists settings`.

## Signed recommended lists

Once, in the `geolist` account:

1. `~/.local/bin/geo-lists keygen`: creates the key of the lists (line `B2_LISTS_SECRET=`
   of `~/.config/b2/geo-lists.env`) and prints its public key. The secret key never leaves
   that file.
2. Add the section `[recommended]` to `~/.config/b2/geo-lists.toml` (model in
   `package/geo-lists.toml`) with the lists.
3. Give the public key printed: it goes in `B2_LISTS_KEY` of `nodusretis.env`.

Then each run signs and sends the lists that changed.

## Settings

Everything is in `~/.config/b2/geo-lists.toml`, commented, read again before each run;
after changing the time: `systemctl --user restart geo-lists`. An update of the program
leaves the settings and the token alone.

## Updating

Extract the new package the same way, then `~/.local/bin/geo-lists setup` (keeps settings
and token, restarts the service).

## Uninstalling

```sh
systemctl --user disable --now geo-lists
rm ~/.local/bin/geo-lists ~/.local/share/systemd/user/geo-lists*.service
rm -r ~/.local/share/doc/geo-lists
```
Settings, token and working files stay in `~/.config/b2/` and `~/.local/state/geo-lists/`;
delete them by hand if no longer wanted.
