---
title: "Terrain tiers: a middle grid between 1″ and 15″"
status: accepted
updated: 2026-12-18
owner: maintainer's agents
revisit: 2027-06-18
---

# Terrain tiers: a middle grid between 1″ and 15″

## 1. Question

A consumer takes terrain at 1″ (`dem`, 47.0 MB of Nepal main after D-420, LE90 about 18.8 m)
or at 15″ (`dem-coarse`, 0.53 MB, P90 61 m from the 1″ grid, D-225), with nothing between. The
maintainer asked (2026-12-18) for every consumer to take only what it needs, and pointed at
the Swiss Ephemeris, which ships tiers. Should a pack offer a middle grid, at which spacing,
and what does it cost in size and error? This also runs G-INTERP, the decimation gate planned
in [timezone-and-elevation §5.B.5](timezone-and-elevation.md) and never run until now.

## 2. Summary and recommendation

- **Measured on Nepal's built grid:** a 2″ (about 60 m) grid codes to **18.66 MB, 39.8% of the
  1″ grid**, at 2.96 bits a sample against 1.86. Bilinear reading from it adds **P90 6.0 m,
  RMSE 3.65 m** to the 1″ heights; bicubic adds P90 4.75 m, RMSE 2.97 m.
- At 3″ (about 90 m), the error added is P90 9.3 m bilinear and 7.75 m bicubic, and the grid
  codes to about **11.1 MB, 23.6%** (3.96 bits a sample in tiles of 16, scaled to the grid; an
  upper bound, since tiles of 16 cost more than larger ones).
- Either keeps a height well inside the maintainer's P90 ≤ 50 m bar. Added to the 1″ grid's
  LE90 of 18.8 m in quadrature, that gives about 19.7 m at 2″ and 21 m at 3″ (an estimate,
  not a field measurement).
- **Decided (D-423):** terrain tiers are a **new kind, `DEM_TIERS`, in parts** (base = the
  finest tier listed, others keyed by post spacing), in a new component `dem-tiers`. Parts of
  DEM itself would make every released reader refuse the pack (§3.4). The base DEM stays the
  1″ grid and the default (accuracy first). A build lists its tiers in `build.yaml` as data;
  Nepal starts with 2″ and 3″. The 15″ `dem-coarse` stays as it is.
- **Still to test:** bicubic reading on the engine's hot path. It beat bilinear by more than
  10% on every slope class, the gate's own rule for switching, but costs 16 posts a read
  against 4.
- Polynomial fitting in the Swiss Ephemeris style does not carry over (§3.3); tiers do.

## 3. Findings

### 3.1 G-INTERP on Nepal main (data build 50106913641, 2026-12-18)

- **Method:** each 1″ tile was decoded from the pack. Every k-th post was kept, and every other
  post with a full 4 × 4 coarse stencil inside its tile was predicted from the kept ones.
- **Error:** absolute, in metres, against the decoded 1″ post. Heights are quantised to the
  pack's 4 m step (D-420), so percentiles fall on multiples of the step.
- **Slope:** from the 1″ neighbours, with a longitude spacing for 28° N.
- **Tool:** `crates/teigeodata-format/examples/g-interp.rs`.

| k | Slope | Posts | Bilinear RMSE | P90 | P99 | Bicubic RMSE | P90 | P99 |
|---|---|--:|--:|--:|--:|--:|--:|--:|
| 2 | < 10° | 32.8 M | 2.05 | 3.00 | 8.00 | 1.82 | 2.89 | 6.20 |
| 2 | 10–20° | 17.4 M | 3.78 | 6.00 | 12.00 | 2.97 | 4.75 | 9.25 |
| 2 | 20–30° | 26.7 M | 3.88 | 6.00 | 12.00 | 3.09 | 5.00 | 9.50 |
| 2 | 30–45° | 39.2 M | 3.97 | 6.00 | 12.00 | 3.26 | 5.25 | 9.58 |
| 2 | ≥ 45° | 8.0 M | 5.56 | 8.00 | 16.00 | 4.45 | 6.81 | 13.14 |
| 2 | all | 124.1 M | 3.65 | 6.00 | 12.00 | 2.97 | 4.75 | 9.38 |
| 3 | all | 131.0 M | 5.84 | 9.33 | 19.11 | 4.78 | 7.75 | 15.51 |

### 3.2 Size, with the pack's own coder (D-420 step, standard family and thresholds)

| Grid | Tile side | Bytes | Bits a sample |
|---|--:|--:|--:|
| 1″ | 64 | 46,878,995 | 1.862 |
| 1″ | 32 | 50,230,747 | 1.995 |
| 2″ | 32 | 18,659,469 | 2.964 |
| 3″ | 16 | about 11,075,810 (scaled from the top-left 48 × 48 of each tile) | 3.959 |

The 2″ grid was coded in tiles of 32, so its tiles cover the same ground as the 1″ grid's
tiles of 64. At the same tile side, 1″ costs 7% more at 32 than at 64, so a 2″ grid in larger
tiles would come out somewhat below 18.66 MB.

### 3.4 Released readers and a split kind

A released reader (1.4.0) checks each section table entry: a part other than the base of a
kind it knows that takes none is refused ("a part of a kind that takes none"), and the whole
pack with it. A kind it does not know may have parts (`Kind::takes_parts`), and its transport
fetches only sections of a known component (`transport::layout`, "a kind of no component …
is not"). Test `an_unknown_kind_may_come_in_parts` (format, `tests/open.rs`) writes a pack with
an unknown kind in three parts, opens it with today's reader, and shows that DEM parts are
refused. So the tiers take a kind of their own.

### 3.3 The Swiss Ephemeris, and what carries over

- **What it does:**
  - It compresses JPL's DE441 (2.8 GB) to about 124 MB in 51 files of 600 years each, within
    about 1.7 milliarcseconds of it for the Moon.
  - It stores the difference from an analytical mean orbit (VSOP87) as Chebyshev
    polynomials, one anomalistic cycle each. The outer planets are rotated into their mean
    orbital plane first and stored in 4,000-day segments.
- **Its tiers:**
  - Moshier's semi-analytical theory needs no files: under 1″ for the planets, a few
    arcseconds for the Moon, 3000 BCE to 3000 CE.
  - The JPL-derived files are fetched per 600-year span.
  - Asteroids come in files of their own.
- **What carries over:** the "model plus small residual" idea is already the DEM coder: a
  least-squares predictor from the neighbouring posts, then entropy-coded residuals
  ([dem-section](dem-section.md)). Chebyshev fitting suits orbits, which are smooth over long
  spans; terrain is not, and a polynomial over a tile would not beat a per-post predictor.
  The tiers do carry over: no-file fallback ↔ `dem-coarse`, per-period files ↔ per-area tiles
  and split packs (D-191), separate asteroid files ↔ optional components and parts.

## 4. Options compared

| Option | Strengths | Weaknesses | Licence | Maturity / version | Verdict |
|---|---|---|---|---|---|
| 1″ only (today) | Best accuracy | 47 MB or the 15″ grid, nothing between | Copernicus DEM | shipped | keep as the default |
| 2″ tier as well | 18.7 MB; +6 m P90 bilinear | One more tier to build and gate | same | measured here | **recommended** |
| 3″ tier as well | about 11.1 MB; +9.3 m P90 | One more part per release | same | measured here | **recommended** |
| 2″ in place of 1″ | Smallest default | Lowers the first accuracy priority for every consumer | same | — | rejected |

## 5. What we build ourselves, and why

No library offers tiered, entropy-coded terrain in a signed offline pack; the tier reuses the
DEM section's own layout, coder and reader, made by the forge from the pack's 1″ grid as
`dem-coarse` is. G-INTERP becomes a gate run on every build (P90 added error per slope class,
with a budget).

## 6. Impact on the plan

D-423 and an ADR-0040 amendment. Steps, each verified and committed: (1) the format's
`DEM_TIERS` kind, `dem-tiers` component, `Part::terrain` key and label; (2) the forge writes
the tiers listed in `build.yaml`; (3) the engine reads the one installed tier between the DEM
and the coarse grid; (4) the install: `Want::set()` and a first install take the DEM and no
tier, `Choices::terrain` (`tgd install --terrain`, `Store::install_terrain` in every binding)
takes one tier in the DEM's place, a plain reinstall keeps it, and the journal records it
(`terrain`, ignored by older readers); (5) G-INTERP as a CI gate with a budget per tier.
Steps 1–4 are done (2026-12-19); data build 50221956889 built Nepal main and lite with tiers
and passed every gate. Step 5 is done as a forge gate (`dem_coarse::g_interp`): at every fifth
post of the 1″ grid both ways, off the tier's own posts, `Dem::elevation` of the tier against
the DEM's, into 0.1 m bins (bounded memory on any grid). A tier fails the build when its P90
passes 4 m per factor (2″: 8 m, 3″: 12 m), set from Nepal's 3.0 m per factor; the pack report
prints its P50, P90 and P99. It measures the read path, tile edges included, not the
decimation alone as the research run did.

**Measured in CI** (data build 50472802504, 2026-12-19), every gate passed:

| Build | Tier | Bytes | P50 | P90 (budget) | P99 | Points |
|---|---|--:|--:|--:|--:|--:|
| main (GLO-30, DEM 47,013,796 B) | 2″ | 18,063,260 | 1.9 m | 5.9 m (8 m) | 11.9 m | 5,903,958 |
| main | 3″ | 9,784,100 | 2.6 m | 9.3 m (12 m) | 19.1 m | 7,392,600 |
| lite (NASADEM, DEM 50,595,872 B) | 2″ | 18,268,424 | 1.9 m | 5.9 m | 18.0 m | 5,903,958 |
| lite | 3″ | 9,705,228 | 2.6 m | 9.3 m | 23.9 m | 7,392,600 |

The 3″ tier came out smaller than the research estimate (9.8 MB against about 11.1 MB): the
estimate scaled tiles of 16 posts, and the tier is coded in tiles of 64.

Two compatibility traps found on the way: `Component::ALL` is a `[Component; 15]` whose length
is part of its public type, so it stays as released (deprecated) beside the new
`Component::EVERY`; and the C ABI cannot grow `tg_install_options`, so the tier is a scalar
argument of new functions (`tg_store_install_terrain`, `tg_store_install_pass_terrain`),
per [semver](../../06-engineering/semver.md).

## 7. Risks and open items

- The error is measured against GLO-30 itself, not against the ground. The field error comes
  from G-ELEV-P90 against an independent reference (Q-016).
- Only posts inside a tile were scored; posts at tile edges read across tiles in the engine.

## 8. Versions checked

- Copernicus GLO-30 as pinned in `data/sources.lock` (the pack's DEM, data build 50106913641).
- Swiss Ephemeris 2.10.04 documentation, revision 28 November 2026.

## 9. Sources

- [Swiss Ephemeris, file description](https://www.astro.com/swisseph/sweph_e.htm), read 2026-12-18.
- [Swiss Ephemeris documentation](https://www.astro.com/swisseph/swisseph.htm), §2.1.4 and §2.1.1.3, read 2026-12-18.
- [timezone-and-elevation §5.B.5](timezone-and-elevation.md): G-INTERP's definition.
- [dem-coarse](dem-coarse.md), [dem-section](dem-section.md).
