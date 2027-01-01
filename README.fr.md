<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# geo-lists

Tient à jour les listes de relais geohash que les nœuds B2 lisent dans le dépôt public
[wvmscs/nodusretis-org](https://github.com/wvmscs/nodusretis-org) (dossier `geohash/`), à
côté des copies intégrées à `b2` (`crates/b2-geohash/lists/` de wvmscs/nodus-retis, reprises de ces listes avant
chaque release par `scripts/mk_install/geo-lists-refresh.sh (wvmscs/nodus-retis)`). Un seul programme, avec Tor à
l'intérieur, livré en paquet Debian et en `.tar.gz`, lancé une fois par jour sur le serveur
du propriétaire, dans un compte ordinaire (service `systemd --user`, rien installé ni lancé en root). Les nœuds ne testent rien : ils reçoivent des listes déjà triées.

Version de référence en anglais : [README.md](README.md). Installation :
[INSTALL.fr.md](INSTALL.fr.md). Exigences et contrôle de chacune : [SPEC.fr.md](SPEC.fr.md).

## Le passage quotidien

0. **Contrôler** le compte : le jeton GitHub est là et peut écrire dans le dépôt de
   publication, l'horloge est juste (5 minutes au plus d'écart avec GitHub), la clé
   secrète des listes est celle que les nœuds connaissent (`[recommended] public_key`),
   et Tor se connecte. Si un contrôle échoue, le passage ne publie rien et dit quoi
   corriger.
1. **Récupérer** la liste de chaque appli bitchat là où l'appli la prend, par Tor. Une
   liste que l'appli refuserait est ignorée et la précédente gardée, comme l'appli.
2. **Tester** un septième des relais, d'abord les nouveaux ou déplacés, puis ceux testés
   il y a le plus longtemps : chaque relais une fois par semaine, sans fatiguer les
   hébergeurs. Le test (A6 de geohash-relays) dit si le relais accepte les connexions de
   B2. **Mesurer** ensuite combien de temps ces relais gardent un événement (section
   « Durée de garde »).
3. **Trier** : la liste de chaque appli **sans les relais qui refusent B2**, les autres
   lignes inchangées. Le nœud y applique la règle de l'appli (les 5 plus proches) : là où
   rien n'est retiré, il retrouve les relais de bitchat ; ailleurs, il prend le suivant.
   Un relais qui n'accepte plus B2 sort tout seul.
4. **Envoyer** les fichiers sur nodusretis-org en un seul commit, par l'API GitHub, quand
   ils ont changé : en ligne chaque jour où elles changent.
5. **Signer** (section `[recommended]`) : les listes recommandées par le projet (relais
   B2, relais des privés, relais d'un nouveau serveur) en NIP-51, les serveurs Blossom en
   BUD-03, les canaux proposés aux utilisateurs en NIP-51 kind 10009
   (`proposed-channels.json`), les serveurs d'appel des appels de groupe en « MoQ server
   list » de Nests, kind 10112 (`call-servers.json`), et le manifeste en NIP-94
   (`geohash.json`), avec la clé des listes (`B2_LISTS_SECRET`). Un événement n'est signé
   à nouveau que s'il change. Ils partent dans le même commit (dossier `lists/`) et sur nos
   relais, par Tor. `geo-lists keygen` crée la clé, affiche la clé publique
   (`B2_LISTS_KEY` des nœuds) et l'écrit en `[recommended] public_key` si les réglages
   n'en ont pas.

## Durée de garde

Chaque passage mesure aussi combien de temps les relais gardent un événement de chaque
classe. Un relais des listes geohash est mesuré quand le scan le teste et qu'A6 l'accepte.
Un relais des listes recommandées est mesuré au moins une fois en `rotation_days` jours :
quand ses derniers témoins ont `rotation_days` jours, même s'il est aussi dans les listes
geohash.

| Classe | Relais | Témoin |
| --- | --- | --- |
| `ephemeral` (kinds 20000 à 29999) | Listes geohash, `b2_relays` | Kind 29420, sans tag, contenu vide. Si le relais le refuse : kind 20001 avec `g` = la cellule de sonde (pleine mer), contenu vide. |
| `1059` (enveloppe NIP-59) | Listes geohash, `dm_relays`, `inbox_relays` | Kind 1059, `p` = la clé de mesure, contenu chiffré pour elle (NIP-44). |
| `nip29` (kind 9 d'un groupe NIP-29) | `server_relays` | Kind 9 dans le groupe de mesure du relais : fermé, caché, créé une fois (kind 9007), jamais supprimé. |

- La clé de mesure est neuve à chaque scan d'un relais. Elle signe les témoins
  `ephemeral` et `1059`, et répond à AUTH (NIP-42). Ce n'est pas la clé des listes. Elle
  est gardée dans `retention-state.json` pour relire ses témoins. Ce fichier est écrit dès
  l'écriture des témoins, puis à chaque point lu : un passage arrêté garde ses témoins.
- La clé d'un groupe de mesure est dérivée de la clé des listes (HKDF-SHA256, `info` =
  `geo-lists nip29 measure` suivi de l'adresse du relais). Elle n'est jamais écrite. Sans
  la clé des listes, `nip29` n'est pas mesuré.
- Les témoins d'un scan ont le même `created_at`. Un témoin est écrit avec la preuve de
  travail du document NIP-11 du relais, ou d'un refus `pow:`, jusqu'à 26 bits.
- Le scan redemande chaque témoin à ses points (une demande REQ pour les points du même
  moment, un filtre par témoin : `kinds`, `authors`, `since` et `until` = `created_at`
  ± 60 s) :

  | Classe | Pendant le passage du scan | Aux passages des jours suivants |
  | --- | --- | --- |
  | `ephemeral` | 30 s, 1, 2, 4, 8, 15, 30, 60 min | 1 j, 7 j |
  | `1059`, `nip29` | 1 h | 1, 2, 4, 7, 14, 30, 60 j |

  Un point est lu à son âge, jamais avant ; la mesure l'attend pendant le passage. Un
  point manqué (relais injoignable, pas de réponse) est sauté, et la valeur ne change pas.
  Deux demandes au même relais sont espacées de 30 s au moins. La mesure finit au plus 65
  minutes après son début. Les témoins `nip29` ont leur propre clé pour AUTH : ils ont
  leur propre demande.
- Durée de garde d'un témoin : le dernier point auquel le relais l'a rendu. Absent au
  premier point : 0. Témoin refusé, ou lecture refusée après AUTH : pas de valeur. La
  valeur publiée d'une classe est celle du témoin fini le plus récent (absent à un point,
  ou dernier point lu) ; un témoin plus récent la remplace dès qu'il prouve plus. Un
  témoin dont le dernier point a été sauté peut seulement augmenter la valeur.

`retention.json` (relais dans l'ordre des adresses ; un relais sans point lu, ou une
classe sans valeur, est absent ; les mêmes octets tant que rien ne change) : format dans
[README.md](README.md). `keep` donne des secondes ; 0 : le relais ne garde pas.
`auth_read` : le relais a demandé AUTH pour lire. Le fichier est écrit à chaque passage,
dans `<state>/published/`. Mettre `[retention] publish` à vrai seulement après une
release de B2 dont `scripts/mk_install/geo-lists-refresh.sh (wvmscs/nodus-retis)` accepte l'entrée.

## Catalogue de relais

geo-lists sert deux besoins. Les listes geohash restent en phase avec les applis bitchat :
elles ne viennent que des listes des applis. Les autres usages (relais entre nœuds B2,
boîtes de messages privés, annuaires de boîtes, serveurs permanents) gagnent à connaître
beaucoup plus de relais. Avec `[catalogue] enabled = true`, chaque passage tient aussi un
catalogue de relais pour eux, dans `<state>/catalogue.json`. Coupé par défaut.

| Source | Ce qu'elle apporte |
| --- | --- |
| Les listes geohash et `[recommended]` | Les relais déjà connus. |
| Listes de relais des utilisateurs (kind 10002, NIP-65) | Les relais que les utilisateurs nomment, avec le nombre de listes qui nomment chacun. |
| Rapports des surveillants (kind 30166, NIP-66) | Les relais que les autres surveillants signalent. |

- Les kinds 10002 et 30166 sont lus sur `[catalogue] seeds`, par Tor. Une source donne une
  adresse, jamais un verdict : chaque relais est testé avant d'être un candidat.
- Les adresses viennent d'inconnus. Les adresses locales et privées, un nom d'utilisateur
  dans l'adresse, et les adresses de plus de 256 octets sont refusés. Seuls les 50
  premiers relais d'une liste, et 50 relais des rapports d'un surveillant, sont gardés. Le
  catalogue garde 20 000 relais au plus ; les relais des listes geohash et de
  `[recommended]` entrent toujours.
- Les relais des listes geohash gardent leur propre test et sa rotation (7 jours), et sont
  testés d'abord ; le catalogue recopie leurs verdicts. Les autres relais sont testés une
  fois en `[catalogue] rotation_days` jours (30), dans `limit_secs` : environ 110 par
  passage pour 3 300 relais. Après 3 tests de suite sans réponse, un relais n'est testé
  qu'une fois en 90 jours.
- Pour chaque relais : ses sources, les dates de découverte, du dernier test et de la
  dernière réponse, son verdict, et de son document NIP-11 les NIP, le logiciel et sa
  version, `auth`, `payment`, `writes`, `pow` et la taille des messages.
- Un relais qu'aucune source n'a nommé depuis 90 jours, et qui ne répond pas, quitte le
  catalogue.
- Le catalogue ne change jamais `ios.csv`, `android.csv`, `manifest.json` ni les listes
  signées. Une panne ou la limite de temps du catalogue n'arrête jamais les listes.
- Avec le surveillant activé, les verdicts du catalogue sont aussi publiés, avec la
  rotation du catalogue.

### Candidats de chaque usage

| Usage | Exigé | Trié par |
| --- | --- | --- |
| `b2-relays` | Pas de paiement, pas d'écriture restreinte, messages de 64 Kio ou plus | Événements éphémères acceptés, puis durée de garde `ephemeral` |
| `inbox-relays` | Pas de paiement, pas d'écriture restreinte, NIP-42 | Durée de garde `1059` |
| `directory-relays` | Pas de paiement, pas d'écriture restreinte, lecture sans AUTH, essai d'annuaire réussi | Nombre de listes de relais qui nomment le relais |
| `server-relays` | NIP-29 | Durée de garde `nip29` |

- Un relais n'est candidat qu'après son propre test. Un relais dont le document
  NIP-11 ne donne pas la taille des messages n'est pas candidat de `b2-relays`. À égalité : plus
  de listes de relais d'abord, puis l'adresse.
- `geo-lists candidates <usage>` affiche les candidats, le meilleur d'abord. Avec
  `--why`, il affiche aussi les relais écartés, avec la raison. Il lit seulement les
  fichiers de travail et ne change aucune liste signée.
- `[catalogue] measure` (0 par défaut, 20 au plus) : les meilleurs candidats de chaque
  usage reçoivent la mesure de la durée de garde, à leur rotation. Elle écrit des témoins
  sur les relais d'autres personnes. Ces relais ne sont pas dans `retention.json` tant
  qu'aucune liste ne les nomme.

### Essai d'annuaire

Le document NIP-11 ne dit pas de façon sûre si un relais prend le kind 10050. Seul un
essai réel le montre. `[catalogue] directory_test` (0 par défaut) donne le nombre des
meilleurs candidats de `directory-relays` qui reçoivent cet essai, une fois par rotation,
à travers Tor :

1. Publier un événement kind 10050 avec une clé jetable.
2. Attendre 5 secondes. Relire l'événement sur une nouvelle connexion qui ne répond
   jamais à AUTH.
3. Demander son effacement (NIP-09, kind 5), signé par la même clé. Un relais peut
   ignorer cette demande.

| Réponse du relais | Résultat |
| --- | --- |
| Accepté, puis relu | Réussi |
| Kind refusé | Échoué |
| Accepté, mais la lecture demande AUTH | Échoué |
| Accepté, mais introuvable | Échoué |
| Pas de connexion ou pas de réponse | Inconnu : essayé à nouveau à la rotation suivante |

Un relais pas encore essayé est affiché « not verified », après ceux qui ont réussi.
L'essai ne tourne qu'avec `geo-lists run` (jamais avec `--no-push`).

### Choix automatique

`[catalogue] automatic` (vide par défaut) nomme les usages dont geo-lists complète lui-même
la liste signée. Tous les nœuds en mode `recommended` suivent ces listes, donc le
changement est lent et limité :

- Les relais de `[recommended]` sont toujours gardés, en tête et dans leur ordre. Le
  programme ajoute seulement des relais après eux, jusqu'à `automatic_size` relais en
  tout (8).
- Seul un candidat qui a réussi l'essai réel de son usage est ajouté : une durée de garde
  mesurée (plus de 0 pour `inbox-relays` et `server-relays`), ou l'essai d'annuaire pour
  `directory-relays`.
- Un relais ajouté reste tant qu'il remplit les exigences, même si un meilleur apparaît.
  Il part quand il ne les remplit plus, ou après 3 tests de suite sans réponse.
- Au plus un relais est ajouté et un retiré, pour chaque liste et chaque passage.
- Chaque changement est écrit dans le journal avec sa raison
  (`automatic: inbox-relays: added wss://… (best candidate, keeps 172800 s)`).
- `automatic` accepte `b2-relays`, `inbox-relays`, `directory-relays` et
  `server-relays`. Tout autre nom est une erreur de réglage, `dm-relays` et les listes
  geohash compris. Un usage dont l'essai réel est à 0 (`measure`, ou `directory_test`
  pour `directory-relays`) est aussi une erreur de réglage.
- Quand un usage quitte `automatic`, sa liste revient aux relais de `[recommended]` au
  passage suivant.

À activer seulement après une vérification à la main des candidats
(`geo-lists candidates <usage>`).

## Surveillance NIP-66

Avec `[monitor] enabled = true`, la dernière étape d'un passage publie les verdicts sur
Nostr, comme un surveillant de relais
([NIP-66](https://github.com/nostr-protocol/nips/blob/master/66.md)). Les autres clients
Nostr et les autres surveillants peuvent les lire. Coupé par défaut.

- Un événement kind 30166 pour chaque relais testé pendant le passage, quand le verdict
  dit quelque chose de certain. `d` est l'adresse avec un `/` final ; `n` vaut `tor` ou
  `clearnet` ; `R` donne les exigences `auth`, `payment`, `writes` et `pow` (`!` = non
  exigé) ; un tag `N` par NIP du document NIP-11 ; `k` = `20000` ou `!20000` seulement
  après un test d'écriture (`[check] probe = true`) ; `expiration` = l'heure du test + 2
  rotations. La date de l'événement est l'heure du test. Un relais sans réponse, avec un
  certificat ou une redirection refusés, ou avec un chemin dans son adresse ne donne
  aucun événement.
- L'annonce (kind 10166 : `frequency`, contrôles `c`), le profil (kind 0 : `name` et
  `about`) et la liste de relais (kind 10002 : `[monitor] relays`) de la clé du
  surveillant. Ils ne sont signés à nouveau que s'ils changent, contenu compris.
- Les événements partent par Tor vers `[monitor] relays`, au plus `events_per_sec` par
  seconde vers un relais. Un refus n'arrête pas les événements suivants. `rate-limited:`
  ou une absence de réponse arrête le relais pour ce passage : le reste attend le passage
  suivant. `monitor-state.json` garde ce que chaque relais a accepté, et un verdict plus
  vieux qu'une rotation n'est plus envoyé.
- La clé du surveillant est `B2_MONITOR_SECRET=` dans le fichier de jeton, écrite par
  `geo-lists keygen --monitor`. Ce n'est pas la clé des listes : geo-lists refuse la même
  clé. Aucune commande ne l'affiche.
- Une panne du surveillant (pas de clé, tous les relais hors service) n'arrête jamais les
  listes : le passage reste `ok`, le journal dit pourquoi, et les métriques le montrent.

## Programme

| Commande | Fait |
| --- | --- |
| `geo-lists setup` | Prépare le compte, sans root : fichiers de réglages et de jeton s'ils manquent, services utilisateur, activés. Le service démarre seulement quand tous les contrôles passent. |
| `geo-lists check` | Fait les contrôles d'un passage et affiche une ligne par contrôle (`ok` ou `missing`, avec quoi corriger). Ne publie rien. Code de sortie 1 si l'un échoue. |
| `geo-lists serve` | Un passage chaque jour à `[schedule] daily_at_utc` (service utilisateur `geo-lists`). |
| `geo-lists run [--no-push]` | Un passage maintenant ; `--no-push` garde les listes dans `<state>/published`, et n'écrit aucun témoin de durée de garde. |
| `geo-lists status` | L'état en quelques lignes : passage en cours, ou passage arrêté avant sa fin, dernier passage et son résultat, dernier succès, prochain passage, contrôles en échec, relais testés et pas encore testés, durées de garde mesurées. Lit seulement les fichiers de travail. |
| `geo-lists candidates <usage> [--why]` | Les candidats du catalogue pour un usage, le meilleur d'abord ; avec `--why`, aussi les relais écartés et la raison. Lit seulement les fichiers de travail. |
| `geo-lists settings` | Vérifie les réglages, dit où sont les fichiers, et donne chaque réglage avec sa source : `file` (le fichier) ou `built-in` (le programme). |
| `geo-lists keygen` | Voir ci-dessus. N'affiche jamais la clé secrète. |
| `geo-lists keygen --monitor` | Crée la clé du surveillant NIP-66 (`B2_MONITOR_SECRET=` dans le fichier de jeton) si elle manque, et affiche sa clé publique. N'affiche jamais la clé secrète. |
| `geo-lists --version` | La version et le commit des sources. |

Chaque réglage a une seule source. Sa valeur par défaut est dans le programme ; le fichier
de réglages la montre en commentaire, et une ligne du fichier la remplace. Un réglage
absent du fichier prend la valeur du programme : une mise à jour ne demande aucun
changement du fichier.

## Fichiers publiés dans `geohash/`

| Fichier | Contenu |
| --- | --- |
| `ios.csv`, `android.csv` | La liste de chaque appli sans les relais qui refusent B2. |
| `manifest.json` | Lu en premier par le nœud : par liste son SHA-256, sa date de changement, relais gardés et retirés ; l'état des tests. |
| `retention.json` | La durée de garde des relais (section « Durée de garde »). Envoyé, et nommé par le manifeste (plateforme `retention`), seulement avec `[retention] publish = true`. |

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
`health.json` (dernier verdict de chaque relais), `catalogue.json` (catalogue de relais),
`automatic.json` (relais ajoutés par le choix automatique),
`monitor-state.json` (dernière annonce,
profil et liste de relais du surveillant, et date acceptée par chaque relais de
`[monitor] relays` pour chaque événement), `retention-state.json` (témoins de
durée de garde en cours, avec leurs clés de mesure), `published/` (fichiers envoyés,
et `retention.json`),
`published-lists/` (listes signées et `geohash.json` ; une liste vidée quitte le dossier),
`geo-lists.prom` (état du dernier passage), `last-run.txt` (résultat du dernier
passage : `ok`, ou `failed:` et l'erreur), `running.txt` (passage en cours, vidé à sa
fin ; le passage tient un verrou sur ce fichier, que le noyau libère à la fin du
processus ; un deuxième passage ne démarre pas tant que le verrou est tenu), et l'état du client Tor (`tor/`). Le dépôt de publication reçoit un commit les jours où les
listes changent.

### Métriques

geo-lists n'écoute pas le réseau. À la fin de chaque passage, refusé ou non, il écrit le
fichier `<state>/geo-lists.prom`, au format texte de Prometheus. Le fichier est écrit à
côté puis renommé : il n'est jamais lu à moitié écrit. L'agent de la supervision le lit
comme une cible fichier (`url = "file:<chemin absolu>"`, liste `geo-lists`). Les métriques
sont décrites dans [README.md](README.md) (section Metrics) : version et commit, date du
dernier passage et du dernier succès, résultat de chaque contrôle, relais lus, publiés et
retirés, relais qui ont accepté les listes signées, résultat du dernier passage, relais de
l'union par verdict (dont les relais pas encore testés), durées de garde connues et nulles
par classe, témoins en cours, relais du catalogue par verdict, événements du surveillant acceptés, refusés et en attente,
relais du surveillant atteints. La supervision alerte quand le dernier succès a plus de 26
heures, quand le dernier passage a échoué, ou quand un contrôle est à 0.

Le journal (`journalctl --user -u geo-lists`, ou `-u geo-lists-now` pour un passage lancé
à la main) donne le détail de chaque passage : relais testés et verdicts, commit envoyé,
ou l'erreur (`run refused:`, `run failed:`, `run skipped:`).

### Manuel

Ce README, [INSTALL.fr.md](INSTALL.fr.md), `geo-lists --help`, et la page man
[`docs/man/geo-lists.fr.md`](docs/man/geo-lists.fr.md) (`man geo-lists` après installation).

### Gestion des données

- Rétention : chaque fichier garde seulement le dernier état. Un relais sorti de l'union
  quitte `health.json` au passage suivant. Un relais sorti de toutes les listes quitte
  `retention-state.json` et `retention.json` au passage suivant ; un témoin qui ne peut
  plus changer une valeur quitte `retention-state.json`. Rien ne grossit d'un jour à l'autre, sauf le
  cache de Tor, que Tor gère lui-même.
- Purge : arrêter le service et effacer le dossier d'état. Le passage suivant repart des
  listes amont.
- Dédoublonnage : l'union garde chaque relais une fois, par son adresse.
- Formats : CSV (format des applis), JSON, événements Nostr signés (NIP-51, BUD-03, NIP-94).

### Recommandations et estimations

Estimations tirées du code. Le fichier d'état donne ensuite les comptes réels de chaque passage :

- Disque : quelques centaines de ko, plus le cache de Tor (quelques Mo).
- Réseau : une fois par jour, deux listes de quelques dizaines de ko, le document NIP-11
  d'environ 50 relais, un commit GitHub les jours de changement, les listes signées sur
  deux relais. Pour la durée de garde, chaque relais mesuré reçoit 2 témoins par semaine
  (3 pour un relais de serveur, 1 de plus quand la présence remplace T) et 20 demandes au
  plus. Tout passe par Tor, sauf GitHub.
- Temps : la mesure ajoute jusqu'à 65 minutes à un passage.
- Processeur et mémoire : le client Tor domine pendant son démarrage. Entre deux passages,
  le service attend.
- Un petit serveur à l'horloge juste suffit, dans un compte ordinaire. Un passage d'essai
  n'envoie rien : `geo-lists run --no-push`.

## Fabrication et essais

`package/build.sh` fabrique les paquets : programme statique (musl, x86_64 et aarch64), en
`.deb` et en `.tar.gz`, avec les pages de manuel et `SHA256SUMS`. Il refuse de tourner en
root, vérifie les versions de zig et de cargo-zigbuild écrites dans le script, lance
`cargo test --locked` d'abord, et vérifie que chaque programme est lié statiquement. La
version de Rust est figée dans [`rust-toolchain.toml`](rust-toolchain.toml).

`cargo test` (sans réseau) : réglages et valeurs du programme, adresses des listes des
applis comparées au code des applis (`tests/upstream/apps.toml`), règles des applis, part
testée, retrait des refusés, manifeste inchangé, commit GitHub contre un faux serveur,
fichiers signés et `geohash.json`, fichier d'état, contrôles de la clé et de l'horloge, aucune connexion directe dans le programme,
fichiers et services de `setup`, mise à jour d'un compte plus ancien, et le secret
qu'aucune commande n'affiche. Les tests de `crates/b2-lists` de
wvmscs/nodus-retis lisent une copie des fichiers signés de `tests/signed/`, avec les
contrôles des nœuds. Après un changement de leur format : `GEO_LISTS_WRITE_FIXTURES=1 cargo
test`, puis copier `tests/signed/` là-bas. `tests/data/` garde des copies des listes
intégrées à B2. Les pages de manuel demandent `nodus-man` (une crate de wvmscs/nodus-retis)
dans le `PATH`. Publication : [PUBLISHING.fr.md](PUBLISHING.fr.md).
