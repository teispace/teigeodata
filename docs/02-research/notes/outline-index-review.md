---
title: "Outlines, the admin index and substring search: a size review"
status: accepted
updated: 2026-12-19
owner: maintainer's agents
revisit: 2027-06-19
---

# Outlines, the admin index and substring search: a size review

## 1. Question

After the terrain work ([dem-tiers](dem-tiers.md)), boundaries (17.2 MB on disk in Nepal main),
the admin index (7.5 MB) and substring search (3.7 MB) are the largest components left. The
maintainer asked (2026-12-19) for the review of the admin index and substring search and for a
boundary coder A/B before the next release. Is there a better coder for the outline vertices,
and is anything in these components stored twice or shipped where it could be made on the
device?

## 2. Summary and recommendation

- **Boundary coder: keep it.** On Nepal's 1,333,728 outline vertices, the shipped per-block bit
  packing takes 5.26 MB; the best measured alternative, an adaptive entropy coder over
  deltas of deltas, takes 4.48 MB (−15%), Rice codes per block 4.57 MB (−13%). The gain is
  about 0.7 MB on disk for the full-resolution outlines and less on the wire, where zstd
  already takes 9% off the packed bytes. Released readers (1.x) would refuse a new encoding of
  ARCS, so it needs a new kind and two copies during a transition. Not worth it now; the
  outline parts (D-253, D-422) already cut a default install by 14.9 MB by taking fewer
  vertices.
- **Admin index: already lean.** `ADMIN_REGION` is built on ARCS (`encode_on_arcs`): it stores
  no vertices of its own. Its largest columns are the leaf keys (0.42 MB) and each run's first
  vertex (`RUN_X`, `RUN_Y`, 0.81 MB), kept so a query does not decode an arc's delta chain to
  reach it; dropping them trades the admin-at-a-point latency for 0.8 MB. Kept.
- **Substring: already optional twice.** It is its own component (D-199), not installed unless
  asked for, and a device can derive it from the names it holds (`derive::substring`, D-213).
  Nothing to change.
- **Duplicates found:** the `POLYGONS` and `POLY_INDEX` parts at levels of detail 2 and 3 are
  byte for byte the same as the parts at full resolution for the same admin level (rings list
  arcs, and only the arcs' vertices change with the level of detail): about 0.76 MB of the whole
  pack file. No install downloads them twice (an install takes one outline part), so only a
  whole-file download pays. Removing them needs readers to fall back to another part, which
  released readers do not do. Recorded, not changed.

## 3. Findings

### 3.1 Boundary coder A/B

Measured with `crates/teigeodata-format/examples/arcs-coder.rs` on Nepal main (data build
50106913641): 25,187 arcs, 1,333,728 vertices, deltas divided by each arc's decimal scale as
the format stores them. Sizes are for x and y together.

| Coder | Deltas | Deltas of deltas |
|---|--:|--:|
| A: bit packing per 128-vertex block (shipped) | 5,257,408 B (3.942 B/vertex) | 5,166,216 B |
| B: Rice per block, its best k | 4,719,856 B | 4,565,291 B (3.423) |
| C: entropy-coded bit length, raw low bits, order 0 | 4,699,112 B | 4,530,188 B |
| C′: the same, order 1 on the previous bit length | 4,611,053 B | 4,475,646 B (3.356) |
| D: order-0 entropy of the value (bound for a static model) | 4,634,311 B | 4,466,288 B |

The section's own DX and DY columns take 5,424,136 B, the packing plus the columns' framing.
Second-order prediction helps by 2–4%: borders digitised from survey maps run in straight
segments, but turn often enough that a delta is a weak predictor of the next.

### 3.2 Admin index columns

`ADMIN_REGION` (full resolution, 2,655,520 B), by column (`examples/columns.rs`): leaf keys
421,572; run first vertex x 418,332 and y 391,052; run edge 305,004; run region sets 250,076;
fine grid 237,344; set entries 170,172; leaf region sets 160,356; run lengths 104,940; the rest
under 100 kB each. No vertex columns (`X`, `Y`): the index reads the arcs.

### 3.3 Duplicate outline parts

`POLYGONS to level L at lod 2` and `at lod 3` have the same bytes as `POLYGONS to level L` (for
L = 4 the base `POLYGONS`); the same holds for `POLY_INDEX`. Sum over levels 0–4 and both
levels of detail: 603,016 B of POLYGONS and 155,056 B of POLY_INDEX.

## 4. Options compared

| Option | Gain | Cost | Verdict |
|---|---|---|---|
| Keep the coder | — | — | taken |
| Rice per block on deltas of deltas | −13% of outline vertices, about −0.7 MB disk | a new kind or encoding; 1.x readers refuse it; slower decode | not now |
| Adaptive entropy coder | −15% | as above, and a coder per block | not now |
| Drop `RUN_X`/`RUN_Y` from the admin index | −0.8 MB | every admin-at-a-point query decodes arcs | rejected |
| Deduplicate the polygon parts | −0.76 MB of the whole file, none per install | readers must fall back between parts | not now |

## 5. What we build ourselves, and why

Two measurement tools, kept as examples so the numbers can be rerun on any pack: `arcs-coder`
(the coder A/B) and `columns` (bytes per column of every table section).

## 6. Impact on the plan

None: D-424 records the decision. A 2.0 format may revisit the coder (with the deduplication),
when a break is allowed anyway.

## 7. Risks and open items

- The A/B used Nepal's outlines (COD-AB, survey-derived). Countries drawn from OpenStreetMap
  have denser, smoother borders, where second-order prediction may gain more; rerun on India's
  first pack.

## 8. Versions checked

- Nepal main from data build 50106913641 (2026-12-18), the forge at that commit.

## 9. Sources

- [geometry-topology §3.1](geometry-topology.md): the per-arc delta layout and its 3.98 B per
  vertex.
- [dem-tiers](dem-tiers.md), [substring-search](substring-search.md),
  [embedded-layer](embedded-layer.md) (D-213's three ways an index reaches a device).
