<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists : exigences et leurs contrôles

Chaque exigence a un contrôle. « Test » veut dire `cargo test` dans ce dépôt. Le
script de fabrication lance ces tests avant chaque paquet. « Démarrage » veut dire les contrôles que le programme fait avant chaque
passage, et qu'affiche `geo-lists check`.

Version de référence en anglais : [SPEC.md](SPEC.md).

## Exigences

| # | Exigence | Contrôle |
| --- | --- | --- |
| E1 | Lire les listes iOS et Android là où chaque appli les lit, par Tor. | Test : les adresses des `[[source]]` du programme sont celles du code des applis à un commit figé (`tests/upstream/apps.toml`). Démarrage : Tor se connecte. Métrique `geo_lists_source_relays`. |
| E2 | Appliquer les règles des applis à chaque liste (lecture, normalisation). | Test |
| E3 | Une entrée par serveur dans l'union. | Test |
| E4 | Chaque passage teste 1/`rotation_days` des relais, nouveaux et déplacés d'abord. | Test |
| E5 | Retirer seulement les relais qui refusent B2 ; les autres lignes restent, dans leur ordre. | Test |
| E6 | Un manifeste inchangé garde sa date. | Test |
| E7 | Une liste que l'appli refuserait est ignorée ; la copie précédente reste. | Test |
| E8 | Les listes signées sont lisibles par les nœuds. | Test : les fichiers signés sont valides et signés par la clé de `[recommended] public_key`. Les tests de `crates/b2-lists` lisent `tests/signed/` avec les contrôles des nœuds. |
| E9 | Tous les fichiers partent en un commit. | Test, contre un faux serveur |
| E10 | Les listes signées sont aussi sur les relais de `[recommended] relays`. | Métriques `geo_lists_relays_accepted` et `geo_lists_relays_total` |
| E11 | `geohash.json` donne le SHA-256 du `manifest.json` écrit. | Test |
| E12 | Listes et relais seulement par Tor, jamais en direct. | Démarrage : aucun passage sans Tor. Test : la bibliothèque réseau est construite sans ses fonctions par défaut, avec `console` et `arti` seulement ; son type de connexion directe n'existe pas alors. Le test vérifie aussi qu'aucune autre crate n'utilise la bibliothèque. |
| E13 | Rien ne tourne en root. Le `.deb` refuse `apt install` et `dpkg -i`. | Test de `preinst`. Le script de fabrication refuse de tourner en root. |
| E14 | Le jeton et la clé secrète sont seulement dans `geo-lists.env` (mode 600), jamais affichés. | Tests : le mode du fichier ; aucune sortie de `setup`, `keygen` ou `settings` ne contient le secret. |
| E15 | Les services sont valides et pointent vers le programme. | Test |
| E16 | Un passage chaque jour. | Métrique `geo_lists_last_run_timestamp_seconds` |
| E17 | Paquets statiques, musl, x86_64 et aarch64. | Le script de fabrication vérifie que chaque programme est lié statiquement. |
| E18 | Les dépendances ne changent pas toutes seules. | `Cargo.lock` avec `--locked` ; Rust figé dans `rust-toolchain.toml` ; zig et cargo-zigbuild figés dans le script, qui refuse d'autres versions. |
| E19 | Une page de manuel dans chaque paquet, en anglais et en français. | Le script de fabrication l'écrit ; le contrôle des pages de `nodus-man` passe. |
| E20 | Une panne est signalée. | Fichier d'état ; la supervision alerte après 26 heures sans succès, ou quand un contrôle est à 0. |
| E21 | L'horloge est juste. | Démarrage : 5 minutes au plus d'écart avec la `Date` de la réponse de GitHub. |
| E22 | La clé secrète est celle que les nœuds connaissent. | Démarrage : la clé publique de `B2_LISTS_SECRET` est `[recommended] public_key`. Sinon le passage est refusé. |
| E23 | Le jeton GitHub est valide et peut écrire. | Démarrage : le dépôt répond 200 avec le droit d'écriture. |
| E24 | Une mise à jour garde les réglages, le jeton, la clé et les fichiers de travail. | Test de mise à jour d'un compte plus ancien |
| E25 | Chaque réglage a une seule source. | Les valeurs par défaut sont dans le programme. Le fichier de réglages les montre en commentaire. `geo-lists settings` donne la source de chaque valeur. Test : le modèle, sans ses `#`, donne les valeurs du programme. |
| E26 | Durée de garde : un relais qui efface un éphémère après 300 s donne `keep.ephemeral` = 240 ; un relais qui accepte sans stocker donne 0. | Test, contre un relais simulé |
| E27 | Un relais qui refuse le kind 29420 est mesuré avec la présence (kind 20001, cellule de sonde). T et P refusés : pas de valeur. | Test |
| E28 | Un relais qui demande AUTH pour lire donne `auth_read` = true et une valeur ; une lecture refusée après AUTH ne donne pas de valeur. | Test |
| E29 | Un relais qui garde le kind 1059 pendant 3 jours donne `keep.1059` = 172800 après le point de 4 jours. | Test |
| E30 | Le groupe de mesure est créé une fois, signé par la clé dérivée de la clé des listes, qui n'est jamais écrite. | Test |
| E31 | 2 témoins et 20 demandes au plus par relais et par semaine, espacées de 30 s au moins. Une demande par clé qui répond à AUTH : les témoins `nip29` ont la leur. | Test |
| E32 | Deux passages sans changement écrivent le même `retention.json`. | Test |
| E33 | `retention.json` est écrit à chaque passage. Le manifeste le nomme seulement avec `[retention] publish = true`, avec tous les champs d'une entrée de liste. La lecture des versions publiées du nœud accepte ce manifeste. | Test. Test de la lecture du nœud : `crates/b2-geohash/tests/manifest_retention.rs`. |
| E34 | Un point est lu à son âge, jamais avant ; sa valeur est le point. Un point sauté ne baisse pas la valeur. `retention-state.json` n'est lisible que par son compte (mode 600). | Test |
| E35 | `geo-lists status` et `geo-lists.prom` donnent les mêmes chiffres : relais de l'union par dernier verdict, durées de garde connues et nulles par classe, témoins en cours, résultat du dernier passage. `status` lit seulement les fichiers de travail. | Tests |
| E36 | Les témoins sont enregistrés dans `retention-state.json` dès leur écriture, puis à chaque point lu : un passage arrêté les garde. Un passage à la fois : un passage tient un verrou sur `running.txt`, que le noyau libère à la fin de son processus, et un passage ne démarre pas tant que le verrou est tenu ; `geo-lists status` donne le passage en cours, ou le passage arrêté avant sa fin. | Tests |
| E37 | Sans `[monitor] enabled = true`, rien ne change : aucune clé demandée, aucun événement, aucune métrique. | Test : `enabled` est faux dans le modèle et par défaut ; aucune métrique du surveillant quand il est coupé. Lecture : `run_steps` n'appelle l'étape du surveillant que s'il est activé. |
| E38 | Chaque verdict donne son événement kind 30166, ou aucun : `usable`, refusé pour AUTH, paiement, écriture limitée ou preuve de travail (tags `R`), refusé au test d'écriture (`k` = `!20000`) : un événement. Certificat ou redirection refusés, pas de réponse, adresse avec un chemin : aucun événement. | Test, un cas par ligne, avec et sans test d'écriture |
| E39 | `d` a une seule forme pour un serveur, avec un `/` final. | Test : `host`, `wss://HOST`, `host:443` et `host/` donnent `wss://host/` ; `host:7447` garde son port ; un chemin ne donne aucun événement. |
| E40 | Un autre lecteur comprend les événements. | Test : `a2::Report::parse` de geohash-relays redonne le relais, les exigences et les kinds ; la signature est valide. |
| E41 | `created_at` est l'heure du test, aussi quand l'événement est renvoyé plus tard. | Test : un envoi refusé, puis un second passage : même `created_at`. |
| E42 | `k` et les contrôles `open`, `read` et `write` n'apparaissent qu'avec un test d'écriture. | Test : `probe = false` n'en donne aucun. |
| E43 | Les exigences viennent des données, pas du texte de `refusals`. Un `health.json` de 0.6.2 se lit. | Test : un fichier de 0.6.2 se charge, et ne donne aucun événement. |
| E44 | Les kinds 0, 10166 et 10002 ne sont signés à nouveau que s'ils changent, contenu compris. | Test : deux passages donnent les mêmes événements ; un nouvel `about` donne un nouveau kind 0 seulement. |
| E45 | Au plus `events_per_sec` événements par seconde vers un relais. | Test avec un relais simulé : les heures d'arrivée. |
| E46 | Un refus n'arrête pas les événements suivants. `rate-limited:` ou une absence de réponse arrête le relais pour ce passage. | Test avec un relais simulé, pour chaque réponse |
| E47 | Une panne du surveillant n'arrête jamais les listes. Le passage reste `ok` ; le journal et les métriques montrent la panne. | Test : sans la clé, l'étape donne 0 relais atteint et aucune erreur. |
| E48 | La clé du surveillant n'est pas la clé des listes, et n'est jamais affichée. | Tests : la clé des listes est refusée comme clé du surveillant ; `keygen`, `keygen --monitor` et `settings` n'affichent jamais un secret. |
| E49 | Tout passe par Tor. | Test E12, inchangé : aucune nouvelle fonction de la bibliothèque réseau. |
| E50 | `monitor-state.json` ne grossit pas. | Test : un passage avec les mêmes verdicts donne le même fichier ; un relais retiré des listes en sort. |
| E51 | Le catalogue ne change jamais les listes geohash ni les listes signées (`dm-relays` compris). | Test : les mêmes entrées, avec et sans catalogue plein, donnent les mêmes octets dans `published/` et `published-lists/`. Les réglages : catalogue coupé, mesures à 0, `automatic` vide. |
| E52 | Une panne ou la limite de temps du catalogue n'arrête jamais les listes. | Test : relais d'amorce hors service : l'étape finit dans sa limite, sans erreur, et n'écrit que `catalogue.json`. |
| E53 | Les relais geohash gardent leur rotation et sont testés d'abord ; le catalogue recopie leurs verdicts. | Tests : 3 300 relais : le plan du catalogue a 110 relais et aucun relais geohash ; les verdicts de `health.json` sont recopiés. |
| E54 | Une source ne rend jamais un relais utilisable. | Test : un relais d'un rapport kind 30166 reste `untested` jusqu'à son propre test. |
| E55 | Une adresse hostile est refusée. | Test : `localhost`, adresses privées, nom d'utilisateur dans l'adresse, 300 octets : aucune n'entre. |
| E56 | Un auteur seul ne peut pas remplir le catalogue. | Test : une liste de 10 000 relais : seuls les 50 premiers sont gardés ; la liste la plus récente d'un auteur compte ; les rapports kind 30166 d'un auteur donnent 50 relais au plus. Un catalogue plein prend quand même les relais des listes. |
| E57 | La découverte passe par Tor, sans la fonction `census` de la bibliothèque réseau. | Test E12, inchangé. |
| E58 | `candidates` applique la table « Candidats de chaque usage » du README. | Tests : un relais pour chaque raison d'être écarté, et l'ordre des autres ; la commande affiche les candidats, puis avec `--why` les relais écartés et leur raison. |
| E59 | Un relais sans réponse est testé moins souvent, puis à nouveau quand il répond. | Tests : 3 échecs : test suivant après 90 jours ; une réponse : la rotation normale ; un relais que la limite de temps a empêché de tester n'a ni verdict ni échec. |
| E60 | Le catalogue ne grossit pas sans limite. | Test : un second passage avec les mêmes sources donne le même fichier ; un relais sans source depuis 90 jours et sans réponse sort. |
| E61 | La mesure de la durée de garde couvre au plus `measure` candidats de chaque usage (20 au plus). Ces relais ne sont pas dans `retention.json`. | Tests : 30 candidats, `measure = 20` : 20 relais ; `measure = 0` : aucun, donc aucun événement écrit pour le catalogue ; un candidat mesuré n'est pas dans `retention.json` tant qu'une liste ne le nomme pas ; `measure = 21` est une erreur de réglage. |
| E62 | L'essai d'annuaire donne le résultat de la table « Essai d'annuaire » du README, sur au plus `directory_test` candidats, et demande l'effacement de son événement. | Test : un relais simulé pour chaque ligne de la table. La lecture est une nouvelle connexion qui ne répond jamais à AUTH. La demande d'effacement a la clé de l'événement. `directory_test = 0` : aucun relais essayé. Un résultat, « Inconnu » compris, attend la rotation suivante. |
| E63 | Sans `automatic`, aucune liste signée ne change à cause du catalogue. | Test : un catalogue plein de bons candidats, `automatic = []` : les réglages tels quels, pas de `automatic.json` ; E51 donne les mêmes octets. |
| E64 | Une liste automatique suit les règles de « Choix automatique » du README. | Tests : relais des réglages gardés en tête, limite de taille, candidat non vérifié, meilleur candidat ignoré, retrait après 3 échecs, un changement par passage, un relais que les réglages nomment maintenant, retour aux réglages. |
| E65 | Une mauvaise valeur de `automatic` est refusée à la lecture des réglages. | Test : `dm-relays`, `ios`, `geohash`, et `inbox-relays` avec `measure = 0`, `directory-relays` avec `directory_test = 0` : une erreur claire à chaque fois. |
| E66 | `[recommended] call_servers` donne `call-servers.json` : une « MoQ server list » de Nests (kind 10112), une étiquette `server` par serveur (routeur MoQ, puis service d'accès), dans l'ordre, signée à nouveau seulement quand elle change. Vide : pas de fichier. Une adresse qui n'est pas `https://` est refusée. | Tests : les étiquettes et le kind ; le même événement quand rien n'a changé ; une adresse `wss://` et une adresse avec une espace refusées ; le fichier de référence `tests/signed/call-servers.json`, lu par les nœuds. |

## Fichier d'état

À la fin de chaque passage, refusé ou non, le programme écrit `<state>/geo-lists.prom`, au
format texte de Prometheus. Il écrit un fichier temporaire, puis le renomme : le fichier
n'est jamais lu à moitié écrit. Il n'ouvre aucun port. Les métriques sont décrites dans
[SPEC.md](SPEC.md).

Alertes : `time() - geo_lists_last_success_timestamp_seconds > 26 * 3600`,
`geo_lists_last_run_ok == 0`, ou un `geo_lists_check_ok == 0`.

## Données gardées

| Élément du dossier d'état | Gardé | Retiré |
| --- | --- | --- |
| `upstream/<source>.csv` | La dernière copie valide | Remplacée quand la liste amont change |
| `state.json`, `union.csv` | Le dernier état | Réécrits à chaque passage |
| `health.json` | Un verdict par relais de l'union | Un relais sorti de l'union part au passage suivant |
| `retention-state.json` | Les témoins en cours de chaque relais des listes, avec leurs clés de mesure | Un relais sorti de toutes les listes, et un témoin qui ne peut plus changer une valeur, partent au passage suivant |
| `published/`, `published-lists/` | Les fichiers du dernier passage | Un fichier qui n'est plus publié part |
| `geo-lists.prom`, `last-run.txt` | Le dernier état | Réécrits à chaque passage |
| `running.txt` | Le passage en cours | Vidé à la fin du passage |
| `tor/` | Le cache de l'annuaire de Tor | Par Tor |

Rien ne grandit d'un jour à l'autre, sauf le cache de Tor, que Tor borne. Un test vérifie
qu'un second passage avec les mêmes listes n'écrit rien de plus.

## Estimations pour un passage par jour

| Ressource | Estimation |
| --- | --- |
| Disque | Moins de 1 Mo sans `tor/` ; quelques dizaines de Mo pour `tor/` |
| Réseau | Environ 100 ko pour les deux listes, environ 50 documents NIP-11 d'environ 1 ko, un commit de moins de 100 ko les jours de changement, 4 événements signés vers 2 relais, et le démarrage de Tor (quelques Mo) |
| Processeur | Quelques secondes ; le passage dure surtout le temps de réponse des relais (au plus `limit_secs`), puis la mesure de la durée de garde (au plus 65 minutes) |
| Mémoire | Quelques dizaines de Mo pendant le passage (client Tor) ; peu entre deux passages |

Le fichier d'état donne les comptes réels de chaque passage.

## Clé des listes

| Cas | Ce qui se passe |
| --- | --- |
| Sauvegarde | Une copie hors ligne de la ligne `B2_LISTS_SECRET=`. Rien ne la copie tout seul. |
| Nouveau serveur | Les réglages, le fichier de jeton et le dossier d'état sont copiés. Sans la bonne clé, le passage est refusé (E22) : le programme ne publie jamais sous une autre clé. |
| Clé perdue ou volée | Les nœuds gardent leurs dernières listes. Une nouvelle clé ne leur arrive qu'avec une version de B2 qui porte la nouvelle `B2_LISTS_KEY`. |
| Fin du service | Les nœuds gardent leurs dernières listes sans limite de durée. La supervision alerte après 26 heures. |
| Jeton expiré | Le passage est refusé (E23) ; la supervision alerte. Le jeton est remplacé sans redémarrage. |
