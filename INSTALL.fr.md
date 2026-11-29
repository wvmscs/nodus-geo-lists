<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installer geo-lists sur le serveur

geo-lists tient à jour, une fois par jour, les listes de relais geohash que lisent les
nœuds B2. Il récupère les listes de bitchat, teste un septième des relais, retire ceux qui
refusent B2 et met les listes sur nodusretis-org. Tor est dans le programme : rien d'autre
à installer.

Il tourne dans un compte ordinaire (ici `geolist`), comme service utilisateur
(`systemd --user`). Rien ne s'installe ni ne tourne en root. Réglages, jeton et fichiers de travail sont
dans ce compte.

## Ce qu'il faut

- Un serveur Linux avec systemd (Debian, Ubuntu…), processeur x86_64 (`amd64`) ou ARM
  64 bits (`arm64`). Commande pour savoir lequel : `dpkg --print-architecture`.
- Un compte ordinaire pour geo-lists, par exemple `geolist`.
- Un jeton GitHub pour ce serveur : https://github.com/settings/personal-access-tokens,
  « Generate new token », dépôt `wvmscs/nodusretis-org` seulement, droit **Contents :
  Read and write**.

## Installer (tout dans le compte `geolist`, aucune commande en root)

1. Extraire le paquet dans le compte :
   ```sh
   dpkg-deb -x geo-lists_*_amd64.deb ~/.local
   ```
   Le programme arrive dans `~/.local/bin/geo-lists`. (Le paquet refuse `apt install` et
   `dpkg -i` : il ne s'installe jamais en root.)
2. Préparer et démarrer le service :
   ```sh
   ~/.local/bin/geo-lists setup
   ```
   Il crée `~/.config/b2/geo-lists.toml` (réglages), `~/.config/b2/geo-lists.env` (jeton,
   lisible par le compte seul) et les services dans `~/.local/share/systemd/user/`, puis
   active et démarre le service `geo-lists`. Se connecter au compte directement (ssh), pas
   avec `su` : le service utilisateur a besoin de la session du compte.
3. Mettre le jeton :
   ```sh
   nano ~/.config/b2/geo-lists.env
   ```
   compléter la ligne `GH_TOKEN=` avec le jeton, enregistrer. Le programme relit ce
   fichier à chaque passage : pas besoin de relancer.
4. Pour que le service tourne sans session ouverte et après un redémarrage du serveur,
   une fois : `loginctl enable-linger geolist` (tu t'en charges).

Sans paquet Debian, le `.tar.gz` fait la même chose : extraire, copier `geo-lists` dans
`~/.local/bin/`, puis l'étape 2.

C'est tout. Le passage a lieu chaque jour à 05:10 UTC.

## Vérifier

- Un passage tout de suite : `systemctl --user start geo-lists-now`
  (compter quelques minutes : démarrage de Tor, puis test des relais).
- Ses messages : `journalctl --user -u geo-lists-now`. La dernière ligne dit « sent to
  wvmscs/nodusretis-org » quand les listes ont été mises en ligne, ou « already sent »
  quand rien n'a changé.
- Le service quotidien : `systemctl --user status geo-lists` et
  `journalctl --user -u geo-lists`.
- Où sont les choses : `~/.local/bin/geo-lists settings`.

## Listes recommandées signées

Une fois, dans le compte `geolist` :

1. `~/.local/bin/geo-lists keygen` : crée la clé des listes (ligne `B2_LISTS_SECRET=` de
   `~/.config/b2/geo-lists.env`) et affiche la clé publique. La clé secrète ne sort jamais
   de ce fichier.
2. Ajouter la section `[recommended]` à `~/.config/b2/geo-lists.toml` (modèle dans
   `package/geo-lists.toml`) et y mettre les listes.
3. Donner la clé publique affichée : elle va dans `B2_LISTS_KEY` de `nodusretis.env`.

Ensuite, chaque passage signe et envoie les listes qui ont changé.

## Réglages

Tout est dans `~/.config/b2/geo-lists.toml` (heure du passage, part des relais testés
chaque jour, dépôt de publication…), commenté. Il est relu avant chaque passage ; après un
changement d'heure : `systemctl --user restart geo-lists`. Une mise à jour du programme ne
touche ni aux réglages ni au jeton.

## Mettre à jour

Extraire le nouveau paquet de la même façon, puis `~/.local/bin/geo-lists setup` (il
garde réglages et jeton, et relance le service).

## Désinstaller

```sh
systemctl --user disable --now geo-lists
rm ~/.local/bin/geo-lists ~/.local/share/systemd/user/geo-lists*.service
rm -r ~/.local/share/doc/geo-lists
```
Réglages, jeton et fichiers de travail restent dans `~/.config/b2/` et
`~/.local/state/geo-lists/` ; les effacer à la main si on n'en veut plus.
