# Publishing geo-lists

- French version: [PUBLISHING.fr.md](PUBLISHING.fr.md)

1. `package/build.sh` builds the packages of a version: two `.deb`, two `.tar.gz` and
   `SHA256SUMS`. The maintainer puts them in a draft release.
2. On the owner's Mac, in this repository, one command downloads them, checks them, signs
   them and publishes the pre-release `geo-lists-<version>` on `wvmscs/nodusretis-org`. It
   is a pre-release, never « latest »: the web demo takes the latest release.

```sh
d=$(mktemp -d) && gh release download geo-lists-<version> --repo <repository of the draft> --dir "$d" && (cd "$d" && shasum -a 256 -c SHA256SUMS) && print 'geo-lists <version>: the program that keeps the geohash relay lists of B2 nodes up to date. Install and update: INSTALL.md in each package.' > "$d/notes.md" && scripts/publish.sh --key <fingerprint of the signing key> --notes "$d/notes.md" geo-lists-<version> "$d"/geo-lists*
```

`scripts/publish.sh` signs `SHA256SUMS` with GPG (`SHA256SUMS.asc`). It checks that the key
that signs is `signer.pub.asc` of `wvmscs/nodusretis-org`. It needs GnuPG and the GitHub CLI.
How a user checks the files: `VERIFY.md` of `wvmscs/nodusretis-org`.
