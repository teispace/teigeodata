---
title: "Optimisation and data audit, December 2026"
status: accepted
updated: 2026-12-17
owner: maintainer's agents
revisit: 2027-03-17
---

# Optimisation and data audit, December 2026

## 1. Question

After 1.4.0 and data-2026.12.17, the maintainer asked for a thorough check that the project is
robust, efficient and clean before India (W1): can the packs be smaller, the queries faster,
and the data cleaner? This note records what was measured, what was fixed and what is left.

## 2. Summary and recommendation

- **Fixed, data:**
  - English names on Nepal's units (D-416).
  - The old zones' names on the provinces (D-421, which replaced D-417's wrong rule).
  - IDs kept with a unit's national code when a place splits (D-419).
- **Fixed, size:** a country pack's timezone outlines cut to its own ground (D-418).
- **Decided (D-420):** the DEM height step. ±2 m saves about 26–39% of
  the DEM, about 17 MB of Nepal main's 104 MB, for 0.5% more vertical error (§3.3).
- **Fixed, size:** a first install takes the base outline part alone, 14.9 MB of Nepal main
  less (D-422, §3.4).
- **Checked, no change:**
  - the DEM codec and mask (§3.3);
  - same-name settlements near each other (§3.6);
  - population order between admin levels (§3.6).

## 3. Findings

### 3.1 Where Nepal main's bytes are (data-2026.12.17, `tgd inspect`)

| Component | Bytes | Share |
|---|--:|--:|
| dem | 64,181,356 | 62% |
| boundaries (base and outline parts) | 17,207,076 | 17% |
| admin-index (base and outline parts) | 7,457,368 | 7% |
| search, substring, names | 10,861,388 | 10% |
| timezone-index | 2,007,656 | 2% |
| everything else | 2,343,720 | 2% |

### 3.2 Data faults found

- **Untagged English (D-416).**
  - Cause: COD-AB v02 states `lang: en` for every `adm<N>_name`. The forge ignored it, so 853
    of `app-seed`'s 860 Nepal units were `und-Latn` and `en` covered 6.6%.
  - Same class as D-415: follow the source's own statement of language.
- **Zones merged into provinces (D-417).**
  - GeoNames `ADM2H` "Gandakī Zone" and Wikidata Q9133 (dissolved 2015-09-20) linked to the
    current Gandaki Province through the any-level fallback of `Units::find`.
  - So the province answered `hi` गंडकी अंचल. Bagmati, Koshi, Lumbini and Karnali were the
    same.
- **IDs moving on a split (D-419).**
  - Found by the CI build of D-417 (run 50092732794): `tgd diff` showed 55 places moved and
    19 renamed against data-2026.12.17.
  - Example: the local level Laxmipur Patari lost `tgd:np/vxs` to the former village
    committee split off it, which held more of its source keys.

### 3.3 The DEM

- **Already right:**
  - Masked to the outline plus 5 km and the tiles around every place (D-192), so the
    110,670 tile slots of the box are mostly absent.
  - About 2.66 bits per kept sample on Nepal's terrain.
  - The codec is 24–29% smaller than zstd 19 on deltas and 2.4–2.7× smaller than LERC at the
    same bound, with per-tile random access (benches, phase 3, 2026-11-15).
- **The height step was never measured.** `forge dem-section copernicus-glo30-b11 <box>
  --step-mm N`, 2026-12-17, each a whole 1° Copernicus GLO-30 tile of 12.96 M samples. Every
  run held its bound on 20,000 random points.

| Tile | ±1 m (2,000 mm, today) | ±2 m (4,000 mm) | ±4 m (8,000 mm) |
|---|--:|--:|--:|
| Alps, N45 E007 | 2.375 bits, 3,861,436 B | 1.749 (−26%), 2,846,804 B | 1.323 (−44%), 2,157,000 B |
| Delhi plain, N28 E077 | 1.034 bits, 1,688,600 B | 0.630 (−39%), 1,034,972 B | 0.362 (−65%), 599,600 B |
| Fuji and coast, N35 E138 | 2.649 bits, 4,305,716 B | 1.943 (−27%), 3,161,836 B | 1.438 (−46%), 2,342,844 B |

- **Error added.** Rounding adds an RMS error of step/√12.
  - The steps add 0.58 m, 1.15 m and 2.31 m.
  - Copernicus in Nepal is LE90 18.7 m against ICESat-2 (D-063), about 11.4 m RMS.
  - Combined, LE90 becomes about 18.7, 18.8 and 19.1 m.
  - The maintainer's bar is P90 ≤ 50 m.
- **Size.** Nepal's DEM is mostly mountains, so the Alps and Fuji rows apply: about −27% at
  ±2 m (about 17 MB) and −45% at ±4 m (about 29 MB).
- **Decision (D-420).** ±2 m, which keeps the stored error far below the source's; the
  maintainer left the choice to this research on 2026-12-17.

### 3.4 Outline parts a default install takes

- **What happens:**
  - `Parts::ALL` is the default selection, so a plain install takes every outline part.
  - The engine reads one part, the base unless `LayerOptions` asks for a level or a
    tolerance (`layer.rs`).
- **Cost:** the parts besides the base are 10,121,636 B of boundaries and 4,801,848 B of
  admin-index, 14.9 MB of Nepal main, all at full resolution in the base too.
- **What a fix needs:** a default of the base part only, plus a clean fallback when an app
  later asks for a level of detail it did not install. The fallback must not be a hole read as
  a part.

### 3.5 Timezone outlines (D-418)

- **Before:**
  - Nepal main's REGION held whole Asia/Kolkata, Asia/Dhaka, Asia/Shanghai and two sea zones
    at timezone-boundary-builder's resolution: 2,007,656 B for a country of one zone.
  - Lite's REGION is 368,538 B on the wire, over the admin-0 outline.
- **Now:** cut with the split parts' `zones_in` to the units' and places' box grown by 5 km.

### 3.5a Measured on the built pack (data build 50106913641, 2026-12-18)

Nepal main, `tgd inspect`, data-2026.12.17 against the build with D-416 and D-418..421:

| Section | Before | After | Change |
|---|--:|--:|--:|
| DEM | 64,181,356 | 47,013,796 | −17.2 MB (−26.7%) |
| REGION (timezone-index) | 2,007,656 (6 zones) | 339,208 (3 zones) | −1.67 MB (−83%) |
| NAMES | 1,391,092 | 1,539,296 | +148 kB (D-416's `en` tags) |
| **Whole pack** | **104,058,564** | **85,361,516** | **−18.7 MB (−18.0%)** |

Every golden, accuracy and coverage gate passed on both builds and the seed. D-422 takes a
further 14.9 MB off a first install (the outline parts not read), so a default Nepal main
install falls from 104 MB to about 70 MB.

### 3.6 Data checks with no fault

- **Population order:** no current admin unit has more people than its current parent.
- **Same-name settlements within 2 km:** 7,875 pairs. The distances rise from 100 m to a peak at
  400–500 m and then fall, with no pile-up near the 100 m merge distance. Pairs under 300 m are
  mostly two GeoNames records with consecutive IDs: one source listing two features (upper and
  lower parts of a village). Merging them by distance would lose real places, so nothing
  changes without a source that says they are one.

## 4. Options compared

| Option | Strengths | Weaknesses | Verdict |
|---|---|---|---|
| DEM at ±1 m (until D-420) | the stored error stays smallest | the largest component, 62% of the pack | replaced |
| DEM at ±2 m | −26 to −39% of the DEM; LE90 +0.5% | a change of a stored precision | taken (D-420) |
| DEM at ±4 m | −44 to −65% | LE90 +2%; slopes coarser on flat ground | not recommended now |

## 5. What we build ourselves, and why

Nothing new: each fix reuses a path the forge already has (`zones_in`, `dem::mask`, the
registry's matching).

## 6. Impact on the plan

None on W1's order: these fixes land before India's research. The DEM step (D-420) is
a build parameter (`--step-mm`, per grid in the format) and needs no format change.

## 7. Risks and open items

- **D-417 withdrawn.** Its level-number rule moved Udayapur District's population to a local
  level in CI (run 50100859051); D-421 tells former units by their type words instead, so
  GeoNames' old district records link to today's districts again.
- **Closed by D-427: a former village committee merged into the local level of its name.**
  The sources say which is which: GeoNames classes the old bodies `A.ADM4H` and Wikidata
  `Q1530705`. A cluster classed only so now stays a former unit; one whose records also state
  today's unit (Wikidata's item of Laxmipur Patari is both) links as before, which keeps
  old-name search (golden `LaxmipurPatari`). D-419 keeps the local levels' IDs. Measured
  (data build 50488630239): 886 clusters link to a unit (1,012 before), 2,958 former units
  (2,832); GeoNames' committee record of Laxmipur Patari is now its own former unit, third
  for its name (the one golden hit@1 lost). The municipalities of then ("KathmanduN.P.",
  also `A.ADM4H`) state their type by the profile's abbreviation and link.
- **Open: one old committee, two former units.** GeoNames writes the committees' names
  joined ("JungaThapachaur", "Duwagadhi") and Wikidata spaced or spelled apart ("Junga
  Thapachaur", "Duhagadhi"), so they cluster apart and the pack holds both (golden np-0343,
  np-0346, np-0362, np-0364 rank the GeoNames one second). Present before D-427; TG-22's
  former-unit merge should join them by geometry and level.
- **±2 m has not been run on Nepal's 45 tiles.** The figure is from the three research tiles,
  which bracket Nepal's measured 1.11–2.94 bits.

## 8. Versions checked

- teigeodata 1.4.0 at `main`, 2026-12-17; forge `fast` profile.
- Copernicus GLO-30 research tiles `copernicus-glo30-b11` as pinned in `data/sources.lock`.

## 9. Sources

- OCHA COD-AB Nepal v02 (`codab-np-geojson`, sha256 `9f6713c4…`): feature properties
  `adm3_name`, `lang`.
- Wikidata Q9133, Q9046 (zones, P576 2015-09-20); Q25104016, Q25104015, Q25104008 (provinces),
  read 2026-12-17.
- GeoNames 1283410 (`ADM2H` Gandakī Zone), read 2026-12-17.
- CI data builds 50092732794 and 50100859051; `tgd diff` against data-2026.12.17.
- [Phase 3 benches, DEM](../benches/phase-3.md#all-45-nepal-tiles); D-063, D-104, D-192.
