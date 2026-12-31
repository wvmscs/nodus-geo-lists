<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->
<!-- translation of en: d84cc71e9a49 -->

# geo-lists - tient à jour les listes de relais geohash des nœuds NodusRetis

## SYNOPSIS

`geo-lists` [`--config` *fichier*] *commande*

## DESCRIPTION

Avant chaque passage, geo-lists contrôle son compte. Si un contrôle échoue, il ne publie rien et dit quoi corriger.
geo-lists télécharge les listes de relais des applis bitchat, teste une partie de leurs
relais à travers Tor, retire les relais qui refusent NodusRetis, signe les listes
recommandées et envoie le résultat au dépôt de publication. Il mesure aussi combien de
temps les relais testés gardent un événement de chaque classe, et écrit `retention.json`.
Il tourne une fois par jour,
en service utilisateur. Il ne joint jamais une liste ni un relais sans Tor.

## COMMANDES

- `setup [--files-only]`: Prépare le compte, sans root : fichiers de réglages et de jeton s'ils manquent, puis les services utilisateur. Les services démarrent seulement quand tous les contrôles passent.
- `serve`: Un passage chaque jour à `[schedule] daily_at_utc`. C'est le service utilisateur `geo-lists`.
- `run [--no-push]`: Un passage maintenant. Avec `--no-push`, les fichiers restent dans *état*`/published`, et aucun témoin de durée de garde n'est écrit.
- `status`: L'état en quelques lignes : passage en cours, ou passage arrêté avant sa fin, dernier passage et son résultat, dernier succès, prochain passage, contrôles en échec, relais testés et pas encore testés, durées de garde mesurées. Lit seulement les fichiers de travail.
- `settings`: Vérifie le fichier de réglages et montre où sont les fichiers.
- `check`: Fait les contrôles d'un passage (jeton, droit d'écriture, horloge, clé des listes, Tor) et affiche une ligne pour chacun, avec ce qu'il faut corriger. Code de sortie 1 si l'un échoue.
- `keygen`: Crée la clé des listes recommandées s'il n'y en a pas, et affiche sa ligne `public_key` pour les réglages. N'affiche jamais la clé secrète.
- `candidates` *usage* [`--why`]: Les candidats du catalogue pour *usage* (`b2-relays`, `inbox-relays`, `directory-relays`, `server-relays`), le meilleur d'abord. Avec `--why`, aussi les relais écartés et la raison. Lit seulement les fichiers de travail.
- `keygen --monitor`: Crée la clé du surveillant NIP-66 s'il n'y en a pas, et affiche sa clé publique. N'affiche jamais la clé secrète.

## OPTIONS

- `--config` *fichier*: Fichier de réglages. Par défaut : `~/.config/b2/geo-lists.toml`.

## ENVIRONNEMENT

- `GH_TOKEN`: Jeton GitHub. Sinon la ligne `GH_TOKEN=` de `geo-lists.env`, à côté des réglages.
- `B2_LISTS_SECRET`: Clé secrète des listes recommandées. Sinon la ligne de `geo-lists.env`.
- `B2_MONITOR_SECRET`: Clé secrète du surveillant NIP-66 (`[monitor]`). Sinon la ligne de `geo-lists.env`. Elle doit être différente de la clé des listes.

## FICHIERS

- `~/.config/b2/geo-lists.toml`: Réglages.
- `~/.config/b2/geo-lists.env`: Jetons et clés, mode 600.
- `~/.local/state/geo-lists/`: Fichiers de travail : listes, verdicts, fichiers envoyés, état de Tor. Seul le dernier état est gardé.
- `~/.local/state/geo-lists/catalogue.json`: Le catalogue de relais (`[catalogue]`).
- `~/.local/state/geo-lists/automatic.json`: Les relais ajoutés aux listes de `[catalogue] automatic`.
- `~/.local/state/geo-lists/monitor-state.json`: Ce que chaque relais de `[monitor] relays` a accepté.
- `~/.local/state/geo-lists/retention-state.json`: Témoins de durée de garde en cours, avec leurs clés de mesure.
- `~/.local/state/geo-lists/geo-lists.prom`: État du dernier passage, pour la supervision : date du dernier passage et du dernier succès, résultat de chaque contrôle, relais lus, publiés et retirés, résultat du dernier passage, relais par dernier verdict, durées de garde mesurées.

## EXEMPLES

- `geo-lists check`: Contrôle le compte avant le premier passage.
- `geo-lists run --no-push`: Passage d'essai qui n'envoie rien.
- `journalctl --user -u geo-lists`: Lit le résultat des passages.

## VOIR AUSSI

Le README de geo-lists, section Exploitation : entrées, données, estimations.
