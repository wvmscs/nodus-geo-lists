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
   BUD-03, et le manifeste en NIP-94
   (`geohash.json`), avec la clé des listes (`B2_LISTS_SECRET`). Un événement n'est signé
   à nouveau que s'il change. Ils partent dans le même commit (dossier `lists/`) et sur nos
   relais, par Tor. `geo-lists keygen` crée la clé et affiche la clé publique
   (`B2_LISTS_KEY` des nœuds).

## Fichiers publiés dans `geohash/`

| Fichier | Contenu |
| --- | --- |
| `ios.csv`, `android.csv` | La liste de chaque appli sans les relais qui refusent B2. |
| `manifest.json` | Lu en premier par le nœud : par liste son SHA-256, sa date de changement, relais gardés et retirés ; l'état des tests. |

## Fabrication et essais (le labo seulement)

la fabrication du labo : fabrique les paquets (binaire statique
musl, x86_64 et aarch64, `.deb` et `.tar.gz`) et fait un passage d'essai sur le labo sans rien
envoyer. `geo-lists,release` met aussi les paquets dans une version brouillon de ce dépôt,
à télécharger par le propriétaire. le labo ne fait jamais tourner la production.
