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
(`systemd --user`). Rien ne tourne en root. Réglages, jeton et fichiers de travail sont
dans ce compte.

## Ce qu'il faut

- Un serveur Linux avec systemd (Debian, Ubuntu…), processeur x86_64 (`amd64`) ou ARM
  64 bits (`arm64`). Commande pour savoir lequel : `dpkg --print-architecture`.
- Un compte ordinaire pour geo-lists, par exemple `geolist`.
- Un jeton GitHub pour ce serveur : https://github.com/settings/personal-access-tokens,
  « Generate new token », dépôt `wvmscs/nodusretis-org` seulement, droit **Contents :
  Read and write**.

## Installer

1. Mettre le programme en place, au choix :
   - **paquet Debian** : il pose le programme dans `/usr/bin` et les services dans
     `/usr/lib/systemd/user`. C'est la seule étape qui demande root, comme pour tout
     paquet :
     ```sh
     sudo apt install ./geo-lists_*_amd64.deb
     ```
   - **sans root du tout** : le `.tar.gz`, dans le compte `geolist` :
     ```sh
     tar xzf geo-lists-*-linux-amd64.tar.gz
     mkdir -p ~/.local/bin && install -m 755 geo-lists-*/geo-lists ~/.local/bin/
     ```
     (ensuite, lancer `~/.local/bin/geo-lists` au lieu de `geo-lists`).
2. Dans le compte `geolist`, préparer et démarrer le service :
   ```sh
   geo-lists setup
   ```
   Il crée `~/.config/b2/geo-lists.toml` (réglages) et `~/.config/b2/geo-lists.env`
   (jeton, lisible par le compte seul), puis active et démarre le service `geo-lists`.
3. Mettre le jeton :
   ```sh
   nano ~/.config/b2/geo-lists.env
   ```
   compléter la ligne `GH_TOKEN=` avec le jeton, enregistrer. Le programme relit ce
   fichier à chaque passage : pas besoin de relancer.
4. Pour que le service tourne sans session ouverte (après un redémarrage du serveur
   aussi), une fois, par l'administrateur :
   ```sh
   sudo loginctl enable-linger geolist
   ```

C'est tout. Le passage a lieu chaque jour à 05:10 UTC.

## Vérifier

- Un passage tout de suite : `systemctl --user start geo-lists-now`
  (compter quelques minutes : démarrage de Tor, puis test des relais).
- Ses messages : `journalctl --user -u geo-lists-now`. La dernière ligne dit « sent to
  wvmscs/nodusretis-org » quand les listes ont été mises en ligne, ou « already sent »
  quand rien n'a changé.
- Le service quotidien : `systemctl --user status geo-lists` et
  `journalctl --user -u geo-lists`.
- Où sont les choses : `geo-lists settings`.

## Réglages

Tout est dans `~/.config/b2/geo-lists.toml` (heure du passage, part des relais testés
chaque jour, dépôt de publication…), commenté. Il est relu avant chaque passage ; après un
changement d'heure : `systemctl --user restart geo-lists`. Une mise à jour du programme ne
touche ni aux réglages ni au jeton.

## Mettre à jour

Installer le nouveau paquet (ou remplacer `~/.local/bin/geo-lists`), puis dans le compte
`geolist` : `geo-lists setup` (il garde réglages et jeton, et relance le service).

## Désinstaller

Dans le compte `geolist` : `systemctl --user disable --now geo-lists`, puis
`sudo apt remove geo-lists` (ou effacer `~/.local/bin/geo-lists` et
`~/.config/systemd/user/geo-lists*.service`). Réglages, jeton et fichiers de travail
restent dans `~/.config/b2/` et `~/.local/state/geo-lists/` ; les effacer à la main si on
n'en veut plus.
