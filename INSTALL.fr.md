<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installer geo-lists sur le serveur

geo-lists tient à jour, une fois par jour, les listes de relais geohash que lisent les
nœuds B2. Il récupère les listes de bitchat, teste un septième des relais, retire ceux qui
refusent B2 et dépose les listes sur nodusretis-org. Tor est dans le programme : rien
d'autre à installer.

Il tourne dans un compte ordinaire (ici `geolist`), en service utilisateur
(`systemd --user`). Rien n'est installé ni lancé en root. Réglages, jeton, clé et fichiers
de travail sont dans ce compte.

Version de référence en anglais : [INSTALL.md](INSTALL.md).

## Il faut

- Un serveur Linux avec systemd (Debian, Ubuntu…), x86_64 (`amd64`) ou ARM 64 bits
  (`arm64`) : `dpkg --print-architecture` le dit.
- Un compte ordinaire pour geo-lists, par exemple `geolist`.
- Un jeton GitHub pour ce serveur : https://github.com/settings/personal-access-tokens,
  dépôt `wvmscs/nodusretis-org` seulement, **Contents : Read and write**.
- La clé secrète des listes : la copie gardée hors ligne. Les réglages portent déjà sa
  clé publique, celle que les nœuds connaissent.

## Installer (tout dans le compte `geolist`)

| Étape | Commande | Résultat |
| --- | --- | --- |
| 1. Télécharger et vérifier | Depuis la release `geo-lists-<version>` de https://github.com/wvmscs/nodusretis-org/releases, télécharger `geo-lists_<version>_amd64.deb` et `SHA256SUMS.asc`. Dans leur dossier : `sha256sum -c --ignore-missing SHA256SUMS.asc`. Pour vérifier aussi la signature : `gpg --verify SHA256SUMS.asc`, après avoir importé la clé `signer.pub.asc` du dépôt. | `OK` |
| 2. L'extraire | `dpkg-deb -x geo-lists_<version>_amd64.deb ~/.local` | `~/.local/bin/geo-lists --version` affiche la version et le commit. Le paquet refuse `apt install` et `dpkg -i`. |
| 3. Préparer le compte | `~/.local/bin/geo-lists setup` | Il écrit `~/.config/b2/geo-lists.toml` (réglages), `~/.config/b2/geo-lists.env` (jeton et clé, lisible par le compte seul) et les services. Il active le service, mais le démarre seulement quand tous les contrôles passent, et il liste ce qui manque. |
| 4. Jeton | Compléter la ligne `GH_TOKEN=` de `~/.config/b2/geo-lists.env` | — |
| 5. Clé | Remettre la ligne `B2_LISTS_SECRET=` de la copie hors ligne dans `~/.config/b2/geo-lists.env`. Nouveau projet seulement : retirer la ligne `public_key` de `geo-lists.toml`, puis `~/.local/bin/geo-lists keygen`. | `keygen` écrit la clé secrète dans `geo-lists.env` et sa clé publique dans `geo-lists.toml`. Une nouvelle clé publique va dans `B2_LISTS_KEY` des nœuds. |
| 6. Contrôler | `~/.local/bin/geo-lists check` | Une ligne par contrôle : `ok`, ou `missing` avec quoi corriger (jeton, droit d'écriture, horloge, clé, Tor). |
| 7. Démarrer | `systemctl --user restart geo-lists` | `systemctl --user status geo-lists` : `active`. |
| 8. Sans session ouverte | `loginctl enable-linger geolist` (l'administrateur du serveur, une fois) | Le service tourne après un redémarrage. |
| 9. Supervision | Dans les réglages de l'agent de supervision de ce compte, ajouter une cible : `job = "geo-lists"`, `url = "file:<chemin>"`, `list = "geo-lists"`, où `<chemin>` est ce qu'affiche `echo "$HOME/.local/state/geo-lists/geo-lists.prom"` | La supervision alerte après 26 heures sans publication, ou quand un contrôle échoue. Il faut la version de l'agent qui lit les fichiers. |

Se connecter directement au compte (ssh), pas avec `su` : le service utilisateur a besoin
de la session du compte. Sans le paquet Debian, le `.tar.gz` fait la même chose : l'extraire,
copier `geo-lists` dans `~/.local/bin/` et le dossier `man` dans `~/.local/share/man`, puis
l'étape 3.

Le passage a lieu chaque jour à 05:10 UTC.

## Vérifier

- Les contrôles, sans passage : `~/.local/bin/geo-lists check`.
- Un passage maintenant : `systemctl --user start geo-lists-now` (quelques minutes : Tor
  démarre, puis les relais sont testés) ; ses messages : `journalctl --user -u geo-lists-now`.
  La dernière ligne dit « sent to wvmscs/nodusretis-org », ou « already sent » si rien n'a
  changé.
- Le service quotidien : `systemctl --user status geo-lists`, `journalctl --user -u geo-lists`.
- L'état en quelques lignes : `~/.local/bin/geo-lists status`.
- Les réglages, et d'où vient chaque valeur : `~/.local/bin/geo-lists settings`.
- Le manuel : `man geo-lists`.

## Réglages

Tout est dans `~/.config/b2/geo-lists.toml`, relu avant chaque passage. Une ligne qui
commence par `#` montre la valeur du programme. Retirer le `#` et donner une valeur pour
choisir la sienne. Après un changement de l'heure du passage :
`systemctl --user restart geo-lists`.

## Mettre à jour

Ce qui change avec la version 0.7.1 :

| Élément | Changement | Action |
| --- | --- | --- |
| Le programme et le manuel | Remplacés. | Étape 2 |
| `geo-lists.toml` : `[recommended] call_servers` | Nouveau, vide par défaut : les serveurs d'appel des appels de groupe. Chaque serveur est une paire : l'adresse de son routeur MoQ, puis l'adresse de son service d'accès (les deux en `https://`). Donné : `call-servers.json` (kind 10112) est signé et envoyé avec les autres listes. | Pour publier : retirer le `#` de `#call_servers = []` et donner les serveurs, par exemple `call_servers = [["https://call.example.org:4443", "https://relay.example.org/auth"]]`. |

Ce qui change avec la version 0.7.0 :

| Élément | Changement | Action |
| --- | --- | --- |
| Le programme et le manuel | Remplacés. Nouvelle commande `geo-lists candidates <usage>`. | Étape 2 |
| `geo-lists.toml` : `[monitor]` | Nouveau, coupé par défaut : publie les verdicts sur Nostr (NIP-66). | Aucune. Pour l'activer : section « Surveillant NIP-66 et catalogue ». |
| `geo-lists.toml` : `[catalogue]` | Nouveau, coupé par défaut : un catalogue de relais au-delà des listes des applis. `measure`, `directory_test` à 0 et `automatic` vide : rien n'est écrit sur les relais d'autres personnes et aucune liste signée ne change. | Aucune. Pour l'activer : section « Surveillant NIP-66 et catalogue ». |
| `geo-lists.env` | Nouvelle ligne `B2_MONITOR_SECRET=`, seulement avec le surveillant activé. | Aucune |
| Fichiers de travail | Nouveaux, seulement avec ces sections activées : `catalogue.json`, `monitor-state.json`, `automatic.json`. | Aucune |
| `geo-lists.prom` | Nouvelles mesures, seulement avec ces sections activées. | Aucune |

Ce qui change avec la version 0.6.2 :

| Élément | Changement | Action |
| --- | --- | --- |
| Le programme et le manuel | Remplacés. Les témoins de durée de garde sont enregistrés pendant le passage : un passage arrêté les garde. `geo-lists status` donne le passage en cours. Un passage à la fois. Un relais des listes recommandées qui est aussi dans une liste geohash est mesuré au passage suivant, puis au moins tous les `rotation_days` jours. | Étape 2 |
| Fichiers de travail | Nouveau : `running.txt`, pendant un passage. | Aucune |

Ce qui change avec la version 0.6.1 :

| Élément | Changement | Action |
| --- | --- | --- |
| Le programme et le manuel | Remplacés. Nouvelle commande `geo-lists status`. | Étape 2 |
| `geo-lists.prom` | Nouvelles métriques : résultat du dernier passage, relais par verdict, durées de garde. | Aucune |
| Fichiers de travail | Nouveau : `last-run.txt`. | Aucune |
| Agent de la supervision | Envoie les nouvelles métriques à partir de sa version 0.3.0. Un agent plus ancien les jette. | Mettre l'agent en 0.3.0 |

Ce qui change avec la version 0.6.0 :

| Élément | Changement | Action |
| --- | --- | --- |
| Le programme et le manuel | Remplacés | Étape 2 |
| Les services | Réécrits | Étape 3 |
| Un passage | Mesure aussi combien de temps les relais gardent un événement (`retention.json`, README « Durée de garde »). Un passage dure jusqu'à 65 minutes de plus. | Aucune |
| `geo-lists.toml` : `[retention] publish` | Nouveau, faux par défaut : `retention.json` est écrit dans les fichiers de travail, mais pas envoyé. | Aucune. Le mettre à vrai seulement à la demande du propriétaire. |
| Fichiers de travail | Nouveau : `retention-state.json`. | Aucune |
| `geo-lists.toml` : autres réglages, `geo-lists.env`, supervision | Inchangés. Un réglage absent prend la valeur du programme. | Aucune |

Depuis une version plus ancienne que 0.5.0, ajouter aussi dans la section `[recommended]`
la ligne `inbox_relays = ["wss://relay001.nodusretis.org", "wss://relay002.nodusretis.org"]`.
Depuis une version plus ancienne que 0.4.0, ajouter aussi la ligne `[recommended]
public_key` qu'affiche `geo-lists check`, et la cible de supervision (étape 9).

Puis : étape 1, étape 2, `~/.local/bin/geo-lists setup` (il garde les réglages, le jeton,
la clé et les fichiers de travail, et redémarre le service quand tous les contrôles
passent), puis `~/.local/bin/geo-lists check`. Pour un passage tout de suite :
`systemctl --user start geo-lists-now`.

## Surveillant NIP-66 et catalogue

Les deux sont coupés après la mise à jour. Activez-les dans cet ordre, une section à la
fois. Chaque changement est lu au passage suivant.

| Étape | Commande | Résultat |
| --- | --- | --- |
| 1. Clé du surveillant | `~/.local/bin/geo-lists keygen --monitor` | Il écrit `B2_MONITOR_SECRET=` dans `~/.config/b2/geo-lists.env` et affiche la clé publique du surveillant. Ce n'est pas la clé des listes. |
| 2. Surveillant | Dans `~/.config/b2/geo-lists.toml`, section `[monitor]` : `enabled = true` et `relays = ["wss://relay001.nodusretis.org", "wss://relay002.nodusretis.org"]` | Après le passage suivant, `journalctl --user -u geo-lists` montre une ligne `monitor:`. |
| 3. Catalogue | Section `[catalogue]` : `enabled = true` | Après le passage suivant, `~/.local/bin/geo-lists candidates inbox-relays --why` liste les candidats et les relais écartés. |
| 4. Mesures | Section `[catalogue]` : `measure = 20`, puis `directory_test = 20` | Elles écrivent des événements sur les relais d'autres personnes. Relisez `geo-lists candidates <usage>` après une rotation (30 jours). |
| 5. Choix automatique | Section `[catalogue]` : `automatic = ["inbox-relays"]`, seulement après une vérification à la main des candidats | Chaque changement d'une liste est une ligne `automatic:` dans le journal. Retour aux réglages : `automatic = []`. |

## Clé des listes

- Sauvegarde : garder une copie hors ligne de la ligne `B2_LISTS_SECRET=` de
  `~/.config/b2/geo-lists.env`. Rien ne la copie tout seul.
- Nouveau serveur : installer (étapes 1 à 4), copier `geo-lists.toml`, `geo-lists.env` et
  `~/.local/state/geo-lists/` de l'ancien serveur, puis l'étape 6. Sans la bonne clé,
  geo-lists refuse de démarrer : il ne publie jamais sous une autre clé par erreur.
- Clé perdue ou volée : les nœuds gardent leurs dernières listes. Une nouvelle clé ne
  leur arrive qu'avec une version de B2 qui porte la nouvelle `B2_LISTS_KEY`.
- Jeton expiré : le passage est refusé et la supervision alerte. Remplacer la ligne
  `GH_TOKEN=` ; pas besoin de redémarrer.

## Désinstaller

```sh
systemctl --user disable --now geo-lists
rm ~/.local/bin/geo-lists ~/.local/share/systemd/user/geo-lists*.service
rm -r ~/.local/share/doc/geo-lists ~/.local/share/man/man1/geo-lists.1 ~/.local/share/man/fr/man1/geo-lists.1
```

Réglages, jeton, clé et fichiers de travail restent dans `~/.config/b2/` et
`~/.local/state/geo-lists/` ; les effacer à la main s'ils ne servent plus. Les nœuds gardent
leurs dernières listes sans limite de durée.
