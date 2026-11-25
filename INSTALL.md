<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installing geo-lists on the server

geo-lists keeps up to date, once a day, the geohash relay lists that B2 nodes read. It
fetches the bitchat lists, tests a seventh of the relays, removes those that refuse B2
and puts the lists on nodusretis-org. Tor is inside the program: nothing else to install.

French version (reference for the owner): [INSTALL.fr.md](INSTALL.fr.md).

## Needed

- A Linux server with systemd (Debian, Ubuntu…), x86_64 (`amd64`) or 64-bit ARM
  (`arm64`): `dpkg --print-architecture` tells which.
- A GitHub token for this server: https://github.com/settings/personal-access-tokens,
  repository `wvmscs/nodusretis-org` only, **Contents: Read and write**.

## Install (Debian, Ubuntu)

```sh
sudo apt install ./geo-lists_*_amd64.deb     # or _arm64.deb
sudo nano /etc/geo-lists/geo-lists.env       # complete GH_TOKEN=
sudo systemctl restart geo-lists
```

The run happens every day at 05:10 UTC.

## Check

- One run now: `sudo systemctl start geo-lists-now`, then `journalctl -u geo-lists-now`
  (last line « sent to wvmscs/nodusretis-org », or « already sent » when nothing changed).
- The daily service: `systemctl status geo-lists`, `journalctl -u geo-lists`.

## Settings

Everything is in `/etc/geo-lists/geo-lists.toml`, commented. After a change:
`sudo systemctl restart geo-lists`. A package upgrade keeps that file.

## Other Linux (no Debian package)

The `geo-lists-<version>-linux-amd64.tar.gz` file holds the program alone (any 64-bit
Linux) and the service files:
```sh
tar xzf geo-lists-*-linux-amd64.tar.gz && cd geo-lists-*/
sudo install -m 755 geo-lists /usr/bin/geo-lists
sudo install -D -m 644 geo-lists.toml /etc/geo-lists/geo-lists.toml
sudo install -m 644 geo-lists.service geo-lists-now.service /etc/systemd/system/
printf 'GH_TOKEN=%s\n' 'THE_TOKEN' | sudo tee /etc/geo-lists/geo-lists.env >/dev/null
sudo chmod 600 /etc/geo-lists/geo-lists.env
sudo systemctl daemon-reload && sudo systemctl enable --now geo-lists
```

## Remove

`sudo apt remove geo-lists` (keeps settings and token) or `sudo apt purge geo-lists`
(erases everything).
