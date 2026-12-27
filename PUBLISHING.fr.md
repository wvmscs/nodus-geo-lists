# Publier geo-lists

- Version anglaise : [PUBLISHING.md](PUBLISHING.md)

1. `package/build.sh` fabrique les paquets d'une version : deux `.deb`, deux `.tar.gz` et
   `SHA256SUMS`. Le mainteneur les dépose dans un brouillon de release.
2. Sur le Mac du propriétaire, dans ce dépôt, une commande les télécharge, les vérifie, les
   signe et publie la pré-release `geo-lists-<version>` sur `wvmscs/nodusretis-org`. C'est
   une pré-release, jamais « latest » : la démo web prend la dernière release.

```sh
d=$(mktemp -d) && gh release download geo-lists-<version> --repo <dépôt du brouillon> --dir "$d" && (cd "$d" && shasum -a 256 -c SHA256SUMS) && print 'geo-lists <version>: the program that keeps the geohash relay lists of B2 nodes up to date. Install and update: INSTALL.md in each package.' > "$d/notes.md" && scripts/publish.sh --key <empreinte de la clé qui signe> --notes "$d/notes.md" geo-lists-<version> "$d"/geo-lists*
```

`scripts/publish.sh` signe `SHA256SUMS` avec GPG (`SHA256SUMS.asc`). Il vérifie que la clé
qui signe est `signer.pub.asc` de `wvmscs/nodusretis-org`. Il demande GnuPG et la CLI GitHub.
Comment un utilisateur vérifie les fichiers : `VERIFY.md` de `wvmscs/nodusretis-org`.
