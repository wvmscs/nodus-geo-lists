<!--
SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Une version de Rust figée pour geo-lists

- Date : 2026-12-14
- Statut : `proposed`.
- Version anglaise (référence) : [`2026-12-14-geo-lists-pinned-toolchain.md`](2026-12-14-geo-lists-pinned-toolchain.md)

## Contexte

La règle 3 d'`AGENTS.md` interdit une toolchain figée sans raison écrite. `tools/geo-lists`
est un programme de production. Il tourne seul sur un serveur, chaque jour. Son paquet doit
être refait de la même façon : les mêmes sources doivent donner le même programme. Avec
`stable`, la version de Rust change toutes les six semaines sur la machine qui fabrique,
sans changement du dépôt.

## Décision

1. `tools/geo-lists/rust-toolchain.toml` fige Rust 1.92.0, avec les deux cibles musl des
   paquets. 1.92 est la version minimale du workspace, et la plus haute `rust-version`
   des dépendances de `tools/geo-lists/Cargo.lock`.
2. `tools/geo-lists/package/build.sh` fige zig et cargo-zigbuild. Il refuse de fabriquer
   avec d'autres versions.
3. Un changement d'une de ces versions est un changement du dépôt, fait exprès, dans une
   pull request.

## Conséquences

- La version figée vaut seulement dans `tools/geo-lists`. Le workspace garde `stable`.
- rustup installe Rust 1.92.0 sur la machine qui fabrique, la première fois.
