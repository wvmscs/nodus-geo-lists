<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Tient à jour les listes de relais geohash que les nœuds B2 lisent dans le dépôt public
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (dossier `geohash/`), à
côté des copies intégrées à `b2` (`crates/b2-geohash/lists/`, reprises de ces listes avant
chaque release par `scripts/mk_install/geo-lists-refresh.sh`). Un seul programme, avec Tor à
l'intérieur, livré en paquet Debian et en `.tar.gz`, lancé une fois par jour sur le serveur
du propriétaire, dans un compte ordinaire (service `systemd --user`, rien installé ni lancé en root). Les nœuds ne testent rien : ils reçoivent des listes déjà triées.

Version de référence en anglais : [README.md](README.md). Installation :
[INSTALL.fr.md](INSTALL.fr.md).

## Le passage quotidien

1. **Récupérer** la liste de chaque appli bitchat là où l'appli la prend, par Tor. Une
   liste que l'appli refuserait est ignorée et la précédente gardée, comme l'appli.
2. **Tester** un septième des relais, d'abord les nouveaux ou déplacés, puis ceux testés
   il y a le plus longtemps : chaque relais une fois par semaine, sans fatiguer les
   hébergeurs. Le test (A6 de geohash-relays) dit si le relais accepte les connexions de
   B2.
3. **Trier** : la liste de chaque appli **sans les relais qui refusent B2**, les autres
   lignes inchangées. Le nœud y applique la règle de l'appli (les 5 plus proches) : là où
   rien n'est retiré, il retrouve les relais de bitchat ; ailleurs, il prend le suivant.
   Un relais qui n'accepte plus B2 sort tout seul.
4. **Envoyer** les fichiers sur nodusretis-org en un seul commit, par l'API GitHub, quand
   ils ont changé (en ligne chaque jour où elles changent).
5. **Signer** (section `[recommended]`) : les listes recommandées par le projet (relais
   B2, relais des privés, relais d'un nouveau serveur) en NIP-51, les serveurs Blossom en
   BUD-03, les canaux proposés aux utilisateurs en NIP-51 kind 10009
   (`proposed-channels.json`), et le manifeste en NIP-94
   (`geohash.json`), avec la clé des listes (`B2_LISTS_SECRET`). Un événement n'est signé
   à nouveau que s'il change. Ils partent dans le même commit (dossier `lists/`) et sur nos
   relais, par Tor. `geo-lists keygen` crée la clé et affiche la clé publique
   (`B2_LISTS_KEY` des nœuds).

## Fichiers publiés dans `geohash/`

| Fichier | Contenu |
| --- | --- |
| `ios.csv`, `android.csv` | La liste de chaque appli sans les relais qui refusent B2. |
| `manifest.json` | Lu en premier par le nœud : par liste son SHA-256, sa date de changement, relais gardés et retirés ; l'état des tests. |

## Exploitation

### Entrées

- Les deux listes amont de `[[source]]`, là où chaque appli bitchat les télécharge. Une
  liste que l'appli refuserait est ignorée ; la copie précédente reste.
- Les relais de l'union de ces listes. Chaque passage en teste `ceil(n / rotation_days)` :
  les nouveaux ou déplacés d'abord, puis ceux testés il y a le plus longtemps. Avec
  `rotation_days = 7`, chaque relais est testé une fois par semaine.
- Le fichier de réglages et le fichier de jeton. Rien d'autre n'est lu.

### Données gardées et mises à jour

Dans `[paths] state` (par défaut `~/.local/state/geo-lists`), écrites une fois par jour :
copie valide de chaque liste amont (`upstream/`), `state.json`, `union.csv`,
`health.json` (dernier verdict de chaque relais), `published/` (fichiers envoyés), et
l'état du client Tor (`tor/`). Le dépôt de publication reçoit un commit les jours où les
listes changent.

### Métriques

Aucune. Raison : geo-lists n'écoute pas le réseau. Le service (`geo-lists serve`) dort
jusqu'au passage du jour, fait un passage, puis se rendort. Un point de métriques
ouvrirait un port sur le serveur de publication pour un passage par jour.

Le résultat de chaque passage est dans le journal (`journalctl --user -u geo-lists`, ou
`-u geo-lists-now` pour un passage lancé à la main). Chaque passage écrit :

- les relais lus dans chaque liste (`ios: N relays`, `android: N relays`) et leur union ;
- les relais testés ce jour-là et les verdicts (`usable`, `refused`, `no answer`,
  `not tested yet`) ;
- les relais publiés et retirés pour chaque liste ;
- les listes recommandées : signées, ou non signées faute de clé ;
- les relais qui ont accepté les listes signées (`on N of M relay(s)`) ;
- le commit envoyé au dépôt de publication, ou `already sent` ;
- une erreur, avec `run failed:` ou `run skipped:`.

Le verdict de chaque relais est aussi gardé dans `health.json`, dans les fichiers de
travail (`geo-lists settings` dit où).

Prévu, quand la supervision le lira : un fichier texte facultatif au format texte de
Prometheus, écrit à la fin de chaque passage (date du dernier passage et du dernier
succès, comptes ci-dessus). Pas de port.

### Manuel

Ce README, [INSTALL.fr.md](INSTALL.fr.md), `geo-lists --help`, et la page man
[`docs/man/geo-lists.fr.md`](docs/man/geo-lists.fr.md) (`man geo-lists` après installation).

### Gestion des données

- Rétention : chaque fichier garde seulement le dernier état. Un relais sorti de l'union
  quitte `health.json` au passage suivant. Rien ne grossit d'un jour à l'autre, sauf le
  cache de Tor, que Tor gère lui-même.
- Purge : arrêter le service et effacer le dossier d'état. Le passage suivant repart des
  listes amont.
- Dédoublonnage : l'union garde chaque relais une fois, par son adresse.
- Formats : CSV (format des applis), JSON, événements Nostr signés (NIP-51, BUD-03, NIP-94).

### Recommandations et estimations

Estimations tirées du code, pas encore mesurées :

- Disque : quelques centaines de ko, plus le cache de Tor (quelques Mo).
- Réseau : une fois par jour, deux listes de quelques dizaines de ko, le document NIP-11
  d'environ 50 relais, un commit GitHub les jours de changement, les listes signées sur
  deux relais. Tout passe par Tor, sauf GitHub.
- Processeur et mémoire : le client Tor domine pendant son démarrage. Entre deux passages,
  le service attend.
- Un petit serveur à l'horloge juste suffit, dans un compte ordinaire. Un passage d'essai
  n'envoie rien : `geo-lists run --no-push`.

## Fabrication et essais

`package/build.sh` fabrique les paquets (binaire statique musl, x86_64 et aarch64, `.deb`
et `.tar.gz`).
