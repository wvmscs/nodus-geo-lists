<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Prépare les listes de relais geohash que les nœuds B2 lisent dans le dépôt public
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (dossier `geohash/`), à la
place des copies figées dans `crates/b2-geohash/lists/`. Tourne sur le labo seulement, par Tor,
et ne publie jamais rien lui-même : chaque changement est une PR que le propriétaire fusionne.

Version de référence en anglais : [README.md](README.md).

## Ce qu'il fait

| Étape | Commande | Résultat |
| --- | --- | --- |
| Récupérer | `geo-lists fetch --out <dossier>` | Télécharge la liste de chaque appli (iOS : `relays/online_relays_gps.csv` de bitchat ; Android : `nostr_relays.csv` de georelays) et la garde **octet pour octet** si l'appli la prendrait ; sinon garde la copie précédente, comme l'appli (aucun relais, ou un hôte iOS à deux endroits). Écrit `union.csv` et `manifest.json`. |
| Tester | `geo-lists check --out <dossier>` | Teste **1/`rotation_days` de l'union** (7 par défaut) : d'abord les relais nouveaux ou déplacés, puis ceux testés il y a le plus longtemps. Avec un passage par jour, chaque relais est testé une fois par semaine, sans fatiguer les hébergeurs. A6 de geohash-relays : document NIP-11 (R1, R2, R5 à R9 refusent ; R8, R11, R13 avertissent) ; un événement d'essai (kind 20000) par relais seulement si `[check] probe = true`. Met à jour `health.json`, qui garde le dernier verdict de chaque relais. |
| Réglage | `geo-lists get <section.clé>` | Affiche un réglage, pour les scripts. |

Les listes des applis ne sont jamais modifiées : un nœud B2 doit choisir les mêmes 5 relais
que les applis pour une cellule, sinon utilisateurs B2 et bitchat ne se voient pas.
`union.csv` est la liste propre à B2 : une entrée par serveur (`normalize_url` de
geohash-relays). Les listes ne sont jamais filtrées : les verdicts de `health.json`
permettent au nœud de sauter un relais qui refuse B2 et de prendre le suivant par distance
pour le trafic B2-B2 (A0 de geohash-relays), même si on ne joint pas bitchat par ce relais
supplémentaire. Un relais qui n'accepte plus de connexions sort ainsi tout seul du choix de B2.

## Fichiers publiés dans `geohash/`

| Fichier | Contenu |
| --- | --- |
| `ios.csv`, `android.csv` | Les listes des applis, octet pour octet (un fichier par `[[source]]`, à son nom). |
| `union.csv` | Un relais par serveur sur toutes les listes, au format des applis. |
| `health.json` | Le dernier verdict de chaque relais de l'union : `usable`, `refused` (avec les exigences non tenues) ou `unknown` (pas de réponse), daté. |
| `manifest.json` | Lu en premier par le nœud : pour chaque fichier son SHA-256 et sa date de dernier changement, les comptes et le résumé du test (`unchecked` : relais pas encore testés). `schema` vaut 1. |

Un passage sans nouveauté écrit les mêmes octets : pas de PR.

## Réglages

Rien dans le code : sources, adresse Tor, test (part par passage, essai d'écriture), dépôt de publication et
horaires sont dans `~/.config/b2/geo-lists.toml` (`B2_GEO_LISTS_CONFIG`), copie de
[`geo-lists.example.toml`](geo-lists.example.toml). Le jeton GitHub est dans
`~/.config/b2/geo-lists.env` (`GH_TOKEN=`, jeton à grain fin limité au dépôt de publication :
Contents et Pull requests en lecture et écriture), hors de tout dépôt.

## Sur le labo

```sh
# une fois : réglages et jeton
cp tools/geo-lists/geo-lists.example.toml ~/.config/b2/geo-lists.toml
printf 'GH_TOKEN=%s\n' '<jeton>' > ~/.config/b2/geo-lists.env && chmod 600 ~/.config/b2/geo-lists.env

# à la main
bash scripts/geo-lists/run.sh fetch     # listes, union, manifeste
bash scripts/geo-lists/run.sh check     # test des relais

# ou planifié ([schedule] des réglages) : deux minuteurs systemd utilisateur
bash scripts/geo-lists/install.sh
```

`run.sh` travaille dans un clone du dépôt de publication (`~/.cache/b2/geo-lists/`), sur la
branche `geohash/update`. Si des fichiers ont changé, il les valide et ouvre une PR, ou
complète celle encore ouverte. La fusionner publie les listes. Tor doit répondre à
`[network] tor_socks` (unité `arti-proxy` du labo).
