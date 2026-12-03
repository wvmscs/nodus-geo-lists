<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->
<!-- translation of en: 29e5b973534a -->

# geo-lists - tient à jour les listes de relais geohash des nœuds NodusRetis

## SYNOPSIS

`geo-lists` [`--config` *fichier*] *commande*

## DESCRIPTION

geo-lists télécharge les listes de relais des applis bitchat, teste une partie de leurs
relais à travers Tor, retire les relais qui refusent NodusRetis, signe les listes
recommandées et envoie le résultat au dépôt de publication. Il tourne une fois par jour,
en service utilisateur. Il ne joint jamais une liste ni un relais sans Tor.

## COMMANDES

- `setup [--files-only]`: Prépare le compte, sans root : fichiers de réglages et de jeton s'ils manquent, puis les services utilisateur, activés et démarrés.
- `serve`: Un passage chaque jour à `[schedule] daily_at_utc`. C'est le service utilisateur `geo-lists`.
- `run [--no-push]`: Un passage maintenant. Avec `--no-push`, les fichiers restent dans *état*`/published`.
- `settings`: Vérifie le fichier de réglages et montre où sont les fichiers.
- `keygen`: Crée la clé des listes recommandées s'il n'y en a pas, et affiche sa clé publique. N'affiche jamais la clé secrète.

## OPTIONS

- `--config` *fichier*: Fichier de réglages. Par défaut : `~/.config/b2/geo-lists.toml`.

## ENVIRONNEMENT

- `GH_TOKEN`: Jeton GitHub. Sinon la ligne `GH_TOKEN=` de `geo-lists.env`, à côté des réglages.
- `B2_LISTS_SECRET`: Clé secrète des listes recommandées. Sinon la ligne de `geo-lists.env`.

## FICHIERS

- `~/.config/b2/geo-lists.toml`: Réglages.
- `~/.config/b2/geo-lists.env`: Jetons et clés, mode 600.
- `~/.local/state/geo-lists/`: Fichiers de travail : listes, verdicts, fichiers envoyés, état de Tor. Seul le dernier état est gardé.

## EXEMPLES

- `geo-lists settings`: Vérifie les réglages avant le premier passage.
- `geo-lists run --no-push`: Passage d'essai qui n'envoie rien.
- `journalctl --user -u geo-lists`: Lit le résultat des passages.

## VOIR AUSSI

Le README de geo-lists, section Exploitation : entrées, données, estimations.
