<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists - keep the geohash relay lists of NodusRetis nodes up to date

## SYNOPSIS

`geo-lists` [`--config` *file*] *command*

## DESCRIPTION

Before each run, geo-lists checks its account. When a check fails, it publishes nothing and says what to correct.
geo-lists downloads the relay lists of the bitchat apps, tests a part of their relays
through Tor, removes the relays that refuse NodusRetis, signs the recommended lists and
sends the result to the publication repository. It also measures how long the relays it
tests keep an event of each class, and writes `retention.json`. It runs once a day as a user service.
It never reaches a list or a relay without Tor.

## COMMANDS

- `setup [--files-only]`: Prepare the account, without root: settings and token files when absent, then the user services. The services start only when every check passes.
- `serve`: Run every day at `[schedule] daily_at_utc`. This is the user service `geo-lists`.
- `run [--no-push]`: Do one run now. With `--no-push`, the files stay in *state*`/published`, and no witness of the retention time is written.
- `status`: The state in a few lines: the run in progress, or a run that stopped before its end, last run and its outcome, last success, next run, failed checks, relays tested and not tested yet, retention times measured. Reads the working files only.
- `candidates` *use* [`--why`]: The candidates of the catalogue for *use* (`b2-relays`, `inbox-relays`, `directory-relays`, `server-relays`), best first. With `--why`, also the relays left out and the reason. Reads the working files only.
- `settings`: Check the settings file and show where the files are.
- `check`: Do the checks of a run (token, write access, clock, key of the lists, Tor) and print one line for each, with what to correct. Exit status 1 when one fails.
- `keygen`: Create the key of the recommended lists when there is none, and print its `public_key` line for the settings. Never prints the secret key.
- `keygen --monitor`: Create the key of the NIP-66 monitor when there is none, and print its public key. Never prints the secret key.

## OPTIONS

- `--config` *file*: Settings file. Default: `~/.config/b2/geo-lists.toml`.

## ENVIRONMENT

- `GH_TOKEN`: GitHub token. Else the line `GH_TOKEN=` of `geo-lists.env`, next to the settings file.
- `B2_LISTS_SECRET`: Secret key of the recommended lists. Else the line of `geo-lists.env`.
- `B2_MONITOR_SECRET`: Secret key of the NIP-66 monitor (`[monitor]`). Else the line of `geo-lists.env`. It must differ from the key of the lists.

## FILES

- `~/.config/b2/geo-lists.toml`: Settings.
- `~/.config/b2/geo-lists.env`: Tokens and keys, mode 600.
- `~/.local/state/geo-lists/`: Working files: lists, verdicts, files sent, Tor state. Only the last state is kept.
- `~/.local/state/geo-lists/catalogue.json`: The catalogue of relays (`[catalogue]`).
- `~/.local/state/geo-lists/automatic.json`: The relays added to the lists of `[catalogue] automatic`.
- `~/.local/state/geo-lists/monitor-state.json`: What each relay of `[monitor] relays` accepted.
- `~/.local/state/geo-lists/retention-state.json`: Witnesses of the retention time in progress, with their measure keys.
- `~/.local/state/geo-lists/geo-lists.prom`: State of the last run, for the supervision: date of the last run and of the last success, result of each check, relays read, published and removed, outcome of the last run, relays by last verdict, retention times measured.

## EXAMPLES

- `geo-lists check`: Check the account before the first run.
- `geo-lists run --no-push`: Do a test run that sends nothing.
- `journalctl --user -u geo-lists`: Read the result of the runs.

## SEE ALSO

The README of geo-lists, section Operating: inputs, data, estimates.
