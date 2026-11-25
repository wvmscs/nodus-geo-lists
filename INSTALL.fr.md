<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Installer geo-lists sur le serveur

geo-lists tient à jour, une fois par jour, les listes de relais geohash que lisent les
nœuds B2. Il récupère les listes de bitchat, teste un septième des relais, retire ceux qui
refusent B2 et met les listes sur nodusretis-org. Tor est dans le programme : rien d'autre
à installer.

## Ce qu'il faut

- Un serveur Linux avec systemd (Debian, Ubuntu…), processeur x86_64 (`amd64`) ou ARM
  64 bits (`arm64`). Commande pour savoir lequel : `dpkg --print-architecture`.
- Un jeton GitHub pour ce serveur : https://github.com/settings/personal-access-tokens,
  « Generate new token », dépôt `wvmscs/nodusretis-org` seulement, droit **Contents :
  Read and write**.

## Installer (Debian, Ubuntu)

1. Copier sur le serveur le fichier `geo-lists_<version>_amd64.deb` (ou `_arm64.deb`).
2. L'installer :
   ```sh
   sudo apt install ./geo-lists_*_amd64.deb
   ```
3. Mettre le jeton dans le fichier prévu (il n'est lisible que par root) :
   ```sh
   sudo nano /etc/geo-lists/geo-lists.env
   ```
   et compléter la ligne `GH_TOKEN=` avec le jeton, puis enregistrer.
4. Relancer le service pour qu'il prenne le jeton :
   ```sh
   sudo systemctl restart geo-lists
   ```

C'est tout. Le passage a lieu chaque jour à 05:10 UTC.

## Vérifier

- Un passage tout de suite : `sudo systemctl start geo-lists-now`
  (compter quelques minutes : démarrage de Tor, puis test des relais).
- Ses messages : `journalctl -u geo-lists-now`. La dernière ligne dit « sent to
  wvmscs/nodusretis-org » quand les listes ont été mises en ligne, ou « already sent »
  quand rien n'a changé.
- Le service quotidien : `systemctl status geo-lists` et `journalctl -u geo-lists`.

## Réglages

Tout est dans `/etc/geo-lists/geo-lists.toml` (heure du passage, part des relais testés
chaque jour, dépôt de publication…), commenté. Après un changement :
`sudo systemctl restart geo-lists`. Une mise à jour du paquet garde ce fichier.

## Autre Linux (sans paquet Debian)

Le fichier `geo-lists-<version>-linux-amd64.tar.gz` contient le programme seul (il marche
sur tout Linux 64 bits) et les fichiers du service :
```sh
tar xzf geo-lists-*-linux-amd64.tar.gz && cd geo-lists-*/
sudo install -m 755 geo-lists /usr/bin/geo-lists
sudo install -D -m 644 geo-lists.toml /etc/geo-lists/geo-lists.toml
sudo install -m 644 geo-lists.service geo-lists-now.service /etc/systemd/system/
printf 'GH_TOKEN=%s\n' 'LE_JETON' | sudo tee /etc/geo-lists/geo-lists.env >/dev/null
sudo chmod 600 /etc/geo-lists/geo-lists.env
sudo systemctl daemon-reload && sudo systemctl enable --now geo-lists
```

## Désinstaller

`sudo apt remove geo-lists` (garde réglages et jeton) ou `sudo apt purge geo-lists` (efface
tout).
