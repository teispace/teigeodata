---
title: "Releases and versioning"
status: accepted
updated: 2026-11-15
---

# Releases and versioning

How the code is versioned and tagged, so a consumer can pin it (TG-01, D-198). Data releases
(packs, the catalog) have their own cadence and keys:
[catalog keys](catalog-keys.md), [ADR-0037](../03-decisions/adr/ADR-0037-keys-and-hosting.md).

## Code

- **One version for the workspace.** Every crate shares `workspace.package.version`; a tag
  `vX.Y.Z` on `main` releases them together. A consumer pins the tag through `git`:

  ```toml
  [dependencies]
  teigeodata-engine = { git = "https://github.com/teispace/teigeodata", tag = "v0.1.0" }
  teigeodata-sync = { git = "https://github.com/teispace/teigeodata", tag = "v0.1.0" }
  ```

  The stable surface and what it needs are published to crates.io (`teigeodata-core`,
  `-blob`, `-format`, `-names`, `-sync`, `-engine`, `-api`, `-server`, `-cli`; D-303, D-310) once the
  maintainer's account holds them; the tags come first.
- **SemVer, 0.x rules until 1.0.** Before 1.0.0 a minor bump (`0.1` → `0.2`) may break the
  public API; a patch bump (`0.1.0` → `0.1.1`) never does. From 1.0.0 only a major bump breaks:
  [what 1.0 promises](semver.md), surface by surface.
- **Stable surface:** the public Rust API of `teigeodata-engine` and `teigeodata-sync`, the
  `tgd` command line and its JSON output. The other crates are public so the bindings and the
  forge can use them; their APIs may change in any minor release before 1.0.
- **The toolchain** is pinned in `rust-toolchain.toml`; the crates build on that version and
  newer (`rust-version`).
- **[CHANGELOG.md](../../CHANGELOG.md)** names every change by area, and every breaking change
  under its own heading with what to change in the calling code. A change that breaks the
  stable surface without a changelog entry is a bug.

## Packs against code

A pack and a reader meet through the [pack format](../04-architecture/pack-format.md), not the
crate version. The format is frozen at 1.0 (D-336): readers skip unknown section kinds,
non-critical tags and extension columns (D-335), and refuse a file whose `min_reader_major`
is above their own. A new section (such as `TZ_RULES`) therefore needs no new code to keep
older packs working, and older readers keep reading newer packs. Packs built for a release
name the reader version they need in the catalog, and a client refuses to download a pack
that needs a newer reader than its own.

## Cutting a release

1. Every gate of the [quality bar](quality-bar.md) is green on `main` in CI.
2. Move the changelog's "Unreleased" section under the new version and date, then
   `cargo xtask bump X.Y.Z`: it writes the version everywhere it is written by hand (the
   workspaces and their path dependencies, the forge's, `bindings/parity.json`, the Dart
   package and its example, the Node package, .NET's `Support.cs` and `.csproj`, the Go
   loader, the site's `site/lib/site.ts`; set its `versionDate` by hand) and the site's install page and runs `cargo update --workspace` in every workspace with a lockfile (CI builds
   each with `--locked`). Then `cargo xtask bindings` (the parity data follows
   `parity.json`); `check-workspace` (in the commit hook and CI) fails on any place left
   behind (D-346). Commit `chore(repo): release vX.Y.Z`.
3. Push, then run the `release` workflow on that commit: first as a dry run
   (`gh workflow run release.yml`; a release candidate is tagged `vX.Y.Z-rc.N` and its dry run
   dispatched on that tag, and every lookup of the last release skips such tags, so the gates
   still compare with the last real release), then for real
   (`gh workflow run release.yml -f dry_run=false`, approved in the `release` environment). It
   builds every artifact as CI does, adds an SBOM per crate and `SHA256SUMS`, attests them,
   verifies every attestation, tags `vX.Y.Z`, and publishes the release with every file
   (D-302). The release also carries each library alone for the Dart hook and Go, pinned by
   the release commit with the root `Package.swift` (D-304), and every registry's own check
   runs first. Check one: `gh attestation verify <file> --repo teispace/teigeodata`. The
   registries, their one-time setup and the checks after a release:
   [the runbook](release-runbook.md) (D-305). A release on GitHub alone, before the registries
   are set up: `-f dry_run=false -f registries=false`. The job's own token pushes the release
   commit and the tags, so no deploy key is needed and no workflow starts from the tag push
   (`pub.yml` stays still); crates.io, npm, PyPI, Maven Central and the Go proxy are skipped.
   Swift and Go install from the tag and the release's files (D-352). Publishing the
   registries afterwards from that tag is not built yet: the version job refuses a tagged
   version (phase 8, 8.6).
4. Check from a scratch project: `cargo build` with the `git` + `tag` dependency above, then
   open a pack with `Layer::open` and answer a `get`.

## Data

The signed catalog is live since 2026-11-23 (D-384). A data release is a GitHub release of its
files, then a catalog release that signs them: [catalog keys, a release](catalog-keys.md#a-release),
which asks the maintainer for the vault's passphrase. The files' release follows the steps
below; the pre-releases before the catalog were made the same way (D-247):

1. Build the packs and layers from a commit on `main` whose CI is green.
2. Tag `data-YYYY.MM.DD` on that commit: `gh release create data-YYYY.MM.DD --target <sha>
   --prerelease`; a second release on one day is `data-YYYY.MM.DD.2`, then `.3` (D-261).
3. Attach the `.tgd` files with their summaries and the attribution, renamed where names would
   clash (`np-summary-lite.md`), plus `SHA256SUMS` (`shasum -a 256`) and `B3SUMS` when `b3sum`
   is at hand. Never the `.key-*` file or the TSV reports. Always `ids-<build>.tar.gz`
   (`cargo xtask ids save <build> <file>`): the ID registries the files were numbered with, so
   the next build keeps every published ID (D-261; `cargo xtask ids restore` puts them back).
   With both lines' archives at hand, also `ids-bridge.tar.gz` (`cargo xtask ids bridges
   ids-lite.tar.gz ids-main.tar.gz ids-bridge.tar.gz`): each namespace's lite IDs to main's
   (D-368). Releases are immutable once published: attach every file before publishing.
4. The notes say what each file is (rows, wire size), the code commit or tag that reads it
   (`git` dependency with `rev` or `tag`), the licence with the attribution, that it is outside
   the signed catalog, and how to verify the checksums.
5. **Name no consumer.** Consumer projects may be private: assets, summaries and notes use
   generic names (a profile's layer is published under a name for what it holds, such as
   `world-np-lite.tgd`), and no gate or doc of a consumer is cited.

The first: [data-2026.11.12](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.12). The latest: [data-2026.12.19](https://github.com/teispace/teigeodata/releases/tag/data-2026.12.19), built in CI (`data-build` run 50498792298) from `51422c23`: Nepal's packs with their terrain tiers (D-423), the 1° terrain cells as packs of their own (D-425, 29 per build), the old local bodies kept apart (D-427), G-ELEV-P90 passed (D-428), and a rebuilt `app-seed`, with the ID registries and the bridge; signed into both catalogs (assets in `catalog-2026.12.19`, `catalog` 08e99306), read by 1.5.0. Signing needs every asset a kept entry names, its deltas included. Before it, [data-2026.12.17](https://github.com/teispace/teigeodata/releases/tag/data-2026.12.17), built in CI (`data-build` run 49922043310) from `bdd2aacf`: Nepal's packs and baselines with valid name text (G-text, D-411), merged former units (D-410), levels read from names (D-412), English country names (D-415), and the first-launch seed `app-seed` (D-413), with the ID registries and the bridge; signed into both catalogs (assets in `catalog-2026.12.17`). Before it, [data-2026.11.22.2](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.22.2), built in CI (`data-build` run 45031540294) from `c05cc20` (Nepal's packs) with the app layers from `59d88f9`: landmarks as `locality` with a class (D-381), काठमाडौं on every level (D-377), the world part's first-level units in English (D-379), and layers that answer the IDs their parts retired (D-382), with the ID registries and the lite-to-main bridge. Before it, [data-2026.11.22](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.22) (Nepal main with wards, `app-np`, `app-world`, the terrain layer and the first bridge, D-366) and [data-2026.11.17](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.17) (the app-sized layer, TG-26). Earlier, [data-2026.11.15](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.15), built in CI (`data-build` run 43733977409) from `6b234d4` for format-1 readers at that commit or later: Nepal's main build for the first time and the lite build, each with populations (D-351), their baselines and ID registries. The world layer and points layer still come from [data-2026.11.14.3](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.14.3), built from `eb8ab5c` for readers at `v0.2.0` or later: ISO 3166 codes world-wide (D-271) in the layer, the baseline and the points layer, every ID kept. Before it, [data-2026.11.14.2](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.14.2) (the layer's aliases, D-268) and [data-2026.11.14](https://github.com/teispace/teigeodata/releases/tag/data-2026.11.14) (one importance scale, D-266; the ID registries and Nepal's pack still come from it).
Since the catalog is live, each data release's packs also go through it: an app on SDK 1.2 or later installs them by name, verified, and readers before 1.2 refuse the catalog's entries (D-384).

## Changelog

| Date | Change | Why |
|---|---|---|
| 2026-11-22 | Data releases carry the lite-to-main ID bridge | D-368 |
| 2026-11-17 | `bump` also writes the site's version and its install page | The site showed 1.0.0 after 1.1.0 |
| 2026-11-15 | `cargo xtask bump` writes the version everywhere; `check-workspace` holds every copy to it | D-346 |
| 2026-11-15 | The `release` workflow tags and publishes a release with SBOMs, checksums and attestations; the build workflows no longer run on tags | phase 5.10a (D-302) |
| 2026-11-12 | Data releases as GitHub pre-releases until the catalog is live; the first, `data-2026.11.12` | consumers need the data before the key ceremony (D-247) |
| 2026-11-11 | The bindings' versions are part of a release (they were left at 0.0.0 by v0.1.0) | the parity test failed |
| 2026-11-11 | First version: one workspace version, SemVer with 0.x rules, `git` tags first | TG-01 (D-198) |
