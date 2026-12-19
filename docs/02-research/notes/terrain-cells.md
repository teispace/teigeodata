---
title: "Terrain cells: the 1″ DEM for the area an app needs"
status: accepted
updated: 2026-12-19
owner: maintainer's agents
revisit: 2027-06-19
---

# Terrain cells: the 1″ DEM for the area an app needs

## 1. Question

After terrain tiers (D-423), an app chooses how coarse its terrain is, but still takes it for a
whole country: 47 MB at 1″ for Nepal, 9.8 MB at 3″. Most apps need precise heights only
around their users (a city, a trek, a district). The maintainer asked (2026-12-19) for terrain
on demand. Can an app take the 1″ grid of an area only, without breaking any reader or store
already released?

## 2. Summary and recommendation

**Cut the DEM into packs of one 1° cell each** (D-425): address the country's, component
`dem-n27e085` (the cell's south-west corner, as Copernicus names its tiles), a DEM section and
nothing else, each tile in the one cell that holds its centre. Measured on Nepal main: 29
cells, a median of 1.34 MB and at most 3.63 MB; Kathmandu's cell is 3.2 MB against 47 MB for
the country, and reads every height the country pack reads. No format, store or engine change:
a DEM-only pack already opens as a layer covering its box, the store installs it by name and
finds it at a point (`locate`), and terrain queries already pass over a layer whose DEM is not
installed to the next that answers. Byte ranges inside the country's DEM (option A) would save
the same bytes but change the store, the journal and the engine's handling of absent bytes.

## 3. Findings

### 3.1 What one cell costs

Nepal main (data build 50106913641, `forge dem-cells`): 29 cells holding 49,180 tiles, 47,364,432
B in all (the DEM's 47,013,796 B plus about 12 KB of head and manifest a cell). Median
1,336,000 B, largest 3,629,472 B (n27e086, Everest and Makalu). Cutting and checking took 9.3 s
and 153 MB of memory.

| Cell | Holds | Bytes |
|---|---|--:|
| n27e085 | Kathmandu valley | 3,220,128 |
| n27e086 | Everest | 3,629,472 (largest) |
| n28e083 | Pokhara, Annapurna | about 3.5 MB |
| n26e084 | a corner of the Terai | about 29 kB |

### 3.1a The whole path, tried

On 2026-12-19, with throwaway keys: `cargo xtask tuf release` signed the country pack and two
cells into a scratch catalog (`np.dem-n27e085.tgd`, `np.dem-n28e083.tgd`, in Nepal's role like
any pack). `tgd install np.dem-n27e085` fetched 3,211,927 B, and `tgd elevation 27.7172 85.3240`
answered 1301.4 m from the store, as the country pack does. Pokhara had no height until its
cell was installed, then 844.4 m. The trial found one fault: `tgd status` listed every
component for a cell, because the record keeps the set asked for. It now shows what the pack
holds (a CLI test covers it).

### 3.2 Why not byte ranges in the country's DEM (option A)

The transport's frames are at most 1 MiB, on the 16 KiB block-hash grid, and every released
client checks those cuts, so an app could fetch some frames of the DEM. But tiles are stored
row by row across the country, so a frame is a strip about 11 km tall and as wide as the
country; an area of 20 km takes 2–3 such strips (2–3 MB) where a cell takes one compact square.
And the rest of the section would be holes: a query in a hole fails its block hash and returns
an integrity error, so the engine would need a mask of the bytes installed, the store a new
journal field, two-phase planning and a repair that leaves holes alone.

### 3.3 The cell rule

A tile belongs to the cell that holds its centre. Tiles are 64″ (at 1″), so a degree is 56.25
tiles and tile edges do not fall on degree lines; by centre, each tile is in exactly one cell,
cells never overlap and leave no gaps, and a cell's box reaches at most one tile past its
degree lines. The cell index is computed exactly in half-tenths of an arc second.

## 4. Options compared

| Option | Download for Kathmandu | Changes | Verdict |
|---|--:|---|---|
| A: frames of the country's DEM | 2–3 MB | store, journal, engine; holes read as errors today | rejected |
| B: a pack per 1° cell | 3.2 MB | forge and recipe only | taken |
| C: a pack per admin unit (province) | 5–10 MB | forge; cells follow politics, not a world grid | rejected (P16) |
| D: 0.5° cells | about 0.8 MB | as B, four times the catalog entries | later, if asked |

## 5. What we build ourselves, and why

`dem::cut` in the format (a window of tiles copied with the section's own coding, O(window),
sharing one implementation with `dem::mask`), and `build::dem_cells` in the forge: the cells'
windows in one pass over rows and columns, the packs, and the check (each cell opens and passes
`check`, the cells hold every tile once, every tile's centre reads the pack's height).

## 6. Impact on the plan

D-425. The recipe's `dem_cells: true` (Nepal) cuts them in every data build, and the data build
ships them beside the pack; a data release signs them into the catalog with the rest (`--pack`
each). The store lists them at a point (`tgd locate`), so an app finds the cell for its user.

## 7. Risks and open items

- **Catalog size:** a world of cells is about 26,000 entries; each country's role lists its own
  (Nepal 29), so a client refreshing one country reads its cells only.
- **Edges of a cell:** a point within half a post of a cell's edge interpolates with posts of
  the next cell; read alone, the cell answers from the posts it has. Install the neighbouring
  cell, or the country's tier underneath, for seamless heights along the edge.
- **Duplicated bytes in the release:** the cells repeat the country pack's DEM as assets
  (47 MB for Nepal); release storage is free and no client downloads both.

## 8. Versions checked

- Nepal main from data build 50106913641 (2026-12-18); the forge at the D-425 commit.

**Shipped 2026-12-19** in data-2026.12.19 and the signed catalogs (`np.dem-<cell>`, 29 per
build), read by 1.5.0: from a fresh store, `tgd install np.dem-n27e085` fetched 3,211,928 B
and read Kathmandu at 1301.4 m (main); lite's `np.dem-n28e083` read Pokhara at 849.9 m.

## 9. Sources

- [dem-tiers](dem-tiers.md), [dem-section](dem-section.md), [transport](../../04-architecture/transport.md).
- Copernicus DEM tile naming (`N27_00_E085_00`), as pinned in `data/sources/copernicus-glo30-np.tiles`.
