---
title: "A seed layer that ships inside an app library"
status: accepted
updated: 2026-12-17
owner: maintainer's agents
revisit: 2027-03-17
---

# A seed layer that ships inside an app library

## 1. Question

TG-35 (#2, P0): a layer small enough to ship inside an app library, so place search works
offline at the first launch, before any pack is downloaded. It holds Nepal's provinces,
districts and 753 local levels (points, no outlines), the world's countries, capitals and cities
of 1,000,000 or more, names in Nepali, English, Hindi and Sanskrit, `search`, and zone rules
for its zones. It must be under 0.5 MB on the wire, in the catalog as `app-seed`, and use the
same ID lines as `app-np` and `app-world`, so a place saved from the seed is the same place
once the full packs arrive. Today's smallest world layer, `baseline`, is 3.65 MB on the wire.
How do we build it, and what does it cost?

## 2. Summary and recommendation

Build it with `forge embed` from a profile, `data/embed/app-seed.yaml`, adding three general
options:

1. **A part may come from another build** (`countries.<cc>.build`). Nepal comes from the main
   build, as `app-np` does. The world comes from the lite build, as `app-world` does. Each
   part keeps its own build's IDs.
2. **A part keeps only some rows** (`keep: { kinds, max_level, min_population }`). Nepal keeps
   the country and units to level 3, plus settlements of 1,000,000 or more. The world keeps
   countries and settlements and drops units and zone areas. A kept row's parent becomes its
   nearest kept ancestor; the merge already does this (`extract`, HIERARCHY).
3. **The world part's rows of a country whose part comes from another build are left out.**
   Lite and main serials are two lines and can collide (Q-038, D-368). In one layer, a lite
   Nepal row would replace or be replaced by an unrelated main row with the same ID.

Capitals are not in a pack: rank exists only during the build, and a PLACES flag would break
1.x readers, which refuse unknown flag bits. So the world part's city cut is made where the
rank is known: `forge world --min-population N` keeps a city of N or more people, or a
national capital (GeoNames `PPLC`). It is a world variant of its own and holds its serials
under its own holder name (D-267), so it never retires the serials `app-world`'s part holds,
and a city keeps the serial it has there.

**Estimate (unverified until CI builds it):** about 6,000 rows (248 countries, about 240
capitals, about 550 cities of 1M+, Nepal's 838 units). At the rate `app-world` measures (3.13
MB for 76,624 rows, about 41 B a row), that is about 250 KB plus the zone rules. The budget is
`wire_kb: 500`, which G-wire enforces.

## 3. Findings

- `app-world-lite` (2026-11-22) holds 70,667 settlements, 4,571 first-level units, 762
  second-level units (India's districts), 376 zone areas and 248 countries. It carries no
  population component, so a population cut must read the world part before the merge drops
  that section, which `forge embed` does.
- GeoNames' `cities15000` and `cities5000` lists include every national capital regardless of
  size ("and capitals", in `sources.lock`'s titles). `PPLC` ranks 4 in
  `sources::settlement_rank`.
- `extract::merge` keeps a row's nearest kept ancestor as its parent. Dropping the world's
  units gives a city its country as parent; dropping Nepal's wards gives nothing up, since
  they are not asked for.
- Search importance (`pack::importance`) mixes rank and population into one byte, so capitals
  cannot be read back from a pack.

## 4. Options compared

| Option | Strengths | Weaknesses | Verdict |
|---|---|---|---|
| Embed profile with per-part build and keep filters, world cut at build | One general mechanism, data-only per consumer; IDs as the full layers | A new world variant to build | **Chosen** |
| A capital flag in PLACES | Capitals readable everywhere | Breaks every 1.x reader (unknown flag bits refused) | Rejected |
| A capitals list file in `data/` | No new world variant | A second source of truth beside GeoNames' `PPLC` | Rejected |
| Shrink `baseline` | No new layer | 3.65 MB is far from 0.5 MB; drops what other apps need | Rejected |

## 5. What we build ourselves, and why

The three profile options and `--min-population`, each with unit tests. Measurement: CI builds
`app-seed` in the data build, `check-pack` passes (G-wire within 500 KB, G-text, G-name), and
the layer answers a search for Kathmandu, Pokhara's metropolitan city, Delhi and Tokyo with
the IDs `app-np` and `app-world` give them.

## 6. Impact on the plan

A decision row when it lands; `docs/04-architecture/forge.md` (embed options);
`docs/05-data/sizes.md` (the layer's size); the data-build workflow gains a seed job; the
catalog gains `app-seed` at the next data release.

## 7. Risks and open items

- The world variant needs the same name sources as `app-world` (CLDR and Wikidata labels for
  `ne` and `hi`, GeoNames alternates, Wikidata aliases) to carry Nepali, Hindi and Sanskrit
  names.
- India's towns (`world_towns: [in]`) are left out; the seed lists only cities of 1M+.
- A capital with an unknown population is kept by rank, as asked.

## 8. Versions checked

| Thing | Version | Checked on | Where |
|---|---|---|---|
| `app-world-lite` | data-2026.11.22 | 2026-12-17 | `data/build/embed/app-world-lite.tgd` |

## 9. Sources

- GeoNames feature codes (`PPLC`: capital of a political entity), geonames.org, accessed
  2026-12-17.
- D-366, D-368 (`app-world`, the two ID lines), D-267 (world registries and holders).
