<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Tient à jour les listes de relais geohash que les nœuds B2 lisent dans le dépôt public
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (dossier `geohash/`), à
la place des copies figées dans `crates/b2-geohash/lists/`. Tourne sur le labo seulement, une
fois par jour, par Tor. Les nœuds ne testent rien : ils reçoivent des listes déjà triées.

Version de référence en anglais : [README.md](README.md).

## Ce que fait le passage quotidien

1. **Récupérer** : télécharge la liste de chaque appli bitchat là où l'appli la prend. Une
   liste que l'appli refuserait est ignorée et la précédente gardée, comme l'appli.
2. **Tester** : teste **un septième** des relais, d'abord les nouveaux ou déplacés, puis
   ceux testés il y a le plus longtemps : chaque relais une fois par semaine, sans fatiguer
   les hébergeurs. Le test (A6 de geohash-relays) dit si le relais accepte les connexions
   de B2. Le dernier verdict de chaque relais est gardé sur le labo.
3. **Publier** : écrit la liste de chaque appli **sans les relais qui refusent B2**, les
   autres lignes inchangées et dans leur ordre. Le nœud y applique la règle de l'appli
   (les 5 relais les plus proches) : là où rien n'a été retiré, il choisit exactement les
   relais de l'appli et retrouve les utilisateurs bitchat ; là où un relais a été retiré,
   il prend le suivant, ce qui maintient B2-B2. Un relais qui n'accepte plus B2 sort donc
   tout seul. Les listes brutes ne sont pas publiées : un relais qui refuse B2 ne sert à
   rien au nœud, même pour joindre bitchat.
4. **Envoyer** : si un fichier a changé, `scripts/geo-lists/run.sh` le pousse sur
   nodusretis-org (`mode = "direct"`) ou le propose en une PR (`"pr"`).

## Fichiers publiés dans `geohash/`

| Fichier | Contenu |
| --- | --- |
| `ios.csv`, `android.csv` | La liste de chaque appli sans les relais qui refusent B2. |
| `manifest.json` | Lu en premier par le nœud : par liste son SHA-256, sa date de changement, relais gardés et retirés ; l'état des tests. |

## Réglages et mise en place

Rien dans le code : tout est dans `~/.config/b2/geo-lists.toml`, créé depuis
[`geo-lists.example.toml`](geo-lists.example.toml) au premier passage. Le jeton GitHub est
celui que le labo a déjà pour ses autres tâches (`~/.config/b2/veille.env`) ; il doit pouvoir
écrire dans nodusretis-org.

Mise en place sans aucune commande sur le labo : fabrication du labo,
`geo-lists,install` (minuteur quotidien puis un premier passage) ou `geo-lists` (un
passage tout de suite).
