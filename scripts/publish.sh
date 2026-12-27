#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Publishes a pre-release for external testers on the public repository
# wvmscs/nodusretis-org. Run on the owner's Mac only. The files are published as they are,
# plus one file to check them, SHA256SUMS.asc: their SHA-256, signed in clear with the
# owner's GPG key (readable as text, checked with `gpg --verify SHA256SUMS.asc`). The
# public key is not a file of the release: it is signer.pub.asc at the root of the
# repository, and must be the key that signs (checked before publishing).
#
#   scripts/publish.sh [options] TAG FILE...
#
#   -n, --dry-run     sign and check in a temporary folder, print the release, send nothing
#   --key KEY         GPG key that signs (default: gpg's default key)
#   --repo OWNER/NAME target repository (default: B2_RELEASE_REPO, else wvmscs/nodusretis-org)
#   --notes FILE      release notes in Markdown (the testers' text), followed by one line
#                     for specialists: the signing key's fingerprint
#   --latest          a release marked « latest », not a pre-release
#   --replace         TAG is already published: its files, notes and signatures become
#                     the ones given here (files it had that are not given are removed)
#
# Example:
#   scripts/publish.sh --dry-run snapshot_0.30 \
#     ~/b2-dist/NodusRetis-windows.exe ~/b2-dist/NodusRetis-linux.sh
#
# Needs GnuPG and the GitHub CLI (`brew install gnupg gh`, then `gh auth login`).
set -euo pipefail

repo="${B2_RELEASE_REPO:-wvmscs/nodusretis-org}"
key=""
notes=""
dry_run=0
kind=(--prerelease)

replace=0

usage() { sed -n '5,27p' "$0" | sed 's/^# \{0,1\}//'; exit "${1:-0}"; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    -n | --dry-run) dry_run=1 ;;
    --key) key="${2:?--key needs a value}"; shift ;;
    --repo) repo="${2:?--repo needs a value}"; shift ;;
    --notes) notes="${2:?--notes needs a value}"; shift ;;
    --latest) kind=(--latest) ;;
    --replace) replace=1 ;;
    -h | --help) usage 0 ;;
    -*) echo "unknown option: $1" >&2; usage 1 ;;
    *) break ;;
  esac
  shift
done
[[ $# -ge 2 ]] || usage 1
tag="$1"; shift

command -v gpg >/dev/null || { echo "error: GnuPG missing (brew install gnupg)" >&2; exit 1; }
if [[ "$dry_run" == 0 ]]; then
  command -v gh >/dev/null || { echo "error: GitHub CLI missing (brew install gh)" >&2; exit 1; }
  gh auth status >/dev/null 2>&1 || { echo "error: run gh auth login first" >&2; exit 1; }
  if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
    [[ "$replace" == 1 ]] || { echo "error: $repo already has a release $tag (--replace to change its files)" >&2; exit 1; }
  elif [[ "$replace" == 1 ]]; then
    echo "error: $repo has no release $tag to replace" >&2; exit 1
  fi
fi
if command -v sha256sum >/dev/null; then sha() { sha256sum "$@"; }; else sha() { shasum -a 256 "$@"; }; fi

for f in "$@"; do
  [[ -f "$f" ]] || { echo "error: no file $f" >&2; exit 1; }
done
if [[ -n "$notes" ]]; then
  [[ -f "$notes" ]] || { echo "error: no file $notes" >&2; exit 1; }
  notes="$(cd "$(dirname "$notes")" && pwd)/$(basename "$notes")"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
sign_opts=(--batch --yes --armor --detach-sign)
[[ -n "$key" ]] && sign_opts+=(--local-user "$key")

names=()
for f in "$@"; do
  n="$(basename "$f")"
  cp -p "$f" "$work/$n"
  names+=("$n")
done
cd "$work"

echo "==> SHA-256 of ${#names[@]} file(s), signed in clear"
sha "${names[@]}" > SHA256SUMS
gpg "${sign_opts[@]}" --clearsign --output SHA256SUMS.asc SHA256SUMS
rm -f SHA256SUMS

# The signer is the primary key of the signature just made (last field of VALIDSIG).
signer="$(gpg --batch --status-fd 1 --verify SHA256SUMS.asc 2>/dev/null |
  awk '$2 == "VALIDSIG" { print $NF }')"
[[ -n "$signer" ]] || { echo "error: cannot verify SHA256SUMS.asc" >&2; exit 1; }
echo "    signed by $signer"

# The public key the testers are told about: signer.pub.asc of the repository.
key_url="https://github.com/$repo/blob/main/signer.pub.asc"
if command -v gh >/dev/null && gh api "repos/$repo/contents/signer.pub.asc" --jq .content 2>/dev/null |
  base64 -d >repo-key.asc 2>/dev/null && [[ -s repo-key.asc ]]; then
  fprs="$(gpg --batch --with-colons --import-options show-only --import repo-key.asc 2>/dev/null |
    awk -F: '$1 == "fpr" { print $10 }')"
  grep -qxF "$signer" <<<"$fprs" || {
    echo "error: signer.pub.asc of $repo is not the key $signer that signs: put that key there first" >&2
    [[ "$dry_run" == 1 ]] || exit 1
  }
else
  echo "error: $repo has no signer.pub.asc at its root: add it first, e.g." >&2
  echo "  gpg --armor --export-options export-minimal --export $signer > signer.pub.asc" >&2
  [[ "$dry_run" == 1 ]] || exit 1
fi
rm -f repo-key.asc

# The given notes (the testers' text, in their language), then one line for specialists;
# without notes, a short English text with how to check.
given="$notes"
notes="$work/notes.md"
{
  if [[ -n "$given" ]]; then
    cat "$given"
    echo
    echo "---"
    echo
    echo "Pour les spécialistes : \`SHA256SUMS.asc\` donne l'empreinte de chaque fichier, signée par la clé GPG \`$signer\` ([clé publique]($key_url))."
  else
    echo "Pre-release for testers. Not for daily use."
    echo
    echo "Check a file: import the [public key]($key_url) (\`$signer\`), then"
    echo
    echo '```sh'
    echo "gpg --verify SHA256SUMS.asc"
    echo "sha256sum -c SHA256SUMS.asc --ignore-missing   # macOS: shasum -a 256 -c SHA256SUMS.asc --ignore-missing"
    echo '```'
  fi
} > "$notes"

assets=("${names[@]}" SHA256SUMS.asc)

echo "==> release $tag on $repo (${kind[0]#--})"
printf '    %s\n' "${assets[@]}"
if [[ "$dry_run" == 1 ]]; then
  echo "[dry-run] notes:"
  sed 's/^/    /' "$notes"
  echo "[dry-run] nothing sent"
  exit 0
fi
if [[ "$replace" == 1 ]]; then
  # New and changed files first, then the files no longer given, then the notes.
  gh release upload "$tag" "${assets[@]}" --repo "$repo" --clobber
  while read -r old; do
    printf '%s\n' "${assets[@]}" | grep -qxF "$old" \
      || gh release delete-asset "$tag" "$old" --repo "$repo" --yes
  done < <(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name')
  gh release edit "$tag" --repo "$repo" "${kind[@]}" --notes-file "$notes"
  echo "updated: https://github.com/$repo/releases/tag/$tag"
else
  gh release create "$tag" "${assets[@]}" --repo "$repo" "${kind[@]}" \
    --title "NodusRetis $tag" --notes-file "$notes"
  echo "published: https://github.com/$repo/releases/tag/$tag"
fi
