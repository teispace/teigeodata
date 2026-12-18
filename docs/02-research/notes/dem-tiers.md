---
title: "Terrain tiers: a middle grid between 1″ and 15″"
status: research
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
- At 3″ (about 90 m), the error added is P90 9.3 m bilinear and 7.75 m bicubic. Its size has
  not been measured; from the 2″ result it should be about 9–10 MB (**unverified**).
- Either keeps a height well inside the maintainer's P90 ≤ 50 m bar. Added to the 1″ grid's
  LE90 of 18.8 m in quadrature, that gives about 19.7 m at 2″ and 21 m at 3″ (an estimate,
  not a field measurement).
- **Recommendation:** offer the 2″ grid as an optional tier. Keep 1″ as the default for
  accuracy, which is the maintainer's first priority, and keep 15″ for phones.
  - Before building: decide between a part of `dem` (ADR-0040) and a section of its own
    (like `DEM_COARSE`); measure 3″ the same way; and test bicubic reading on the engine's
    hot path, since it beat bilinear by more than 10% on every slope class (the gate's own
    rule for switching).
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

The 2″ grid was coded in tiles of 32, so its tiles cover the same ground as the 1″ grid's
tiles of 64. At the same tile side, 1″ costs 7% more at 32 than at 64, so a 2″ grid in larger
tiles would come out somewhat below 18.66 MB.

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
| 3″ tier as well | about 9–10 MB (**unverified**); +9.3 m P90 | Size not measured | same | measured error only | measure next |
| 2″ in place of 1″ | Smallest default | Lowers the first accuracy priority for every consumer | same | — | rejected |

## 5. What we build ourselves, and why

No library offers tiered, entropy-coded terrain in a signed offline pack; the tier reuses the
DEM section's own layout, coder and reader, made by the forge from the pack's 1″ grid as
`dem-coarse` is. G-INTERP becomes a gate run on every build (P90 added error per slope class,
with a budget).

## 6. Impact on the plan

A step after this note: the tier's design decision (part or section), the 3″ measurement,
then the build, the reader's choice of tier, `tgd install` and the gate.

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
