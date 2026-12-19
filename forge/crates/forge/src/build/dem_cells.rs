//! Terrain cells (D-425): the pack's 1″ DEM cut into packs of one 1° × 1° cell each, so an app
//! downloads the terrain around its users (Nepal: a median of 1.3 MB a cell against 47 MB for
//! the country) instead of the country's whole grid.
//!
//! - **A cell is a pack of its own**, address the country's and component `dem-n27e085` (the
//!   cell's south-west corner, as Copernicus names its tiles): a DEM section and nothing else.
//!   Released readers and stores already layer such packs; nothing in the format changes.
//! - **Each tile in exactly one cell:** the cell that holds the tile's centre. Cells never
//!   overlap and leave no gaps; a cell's box is its tiles' extent, a little past the degree
//!   lines.
//! - **Copied, not re-coded** ([`dem::cut`]): every height of a cell is the pack's own.
//! - **Checked** ([`check`]): each cell opens and passes `check`, the cells hold every present
//!   tile of the pack once, and at every tile's centre a cell reads the pack's height.
//! - **World scale:** one pass over the grid's rows and columns finds the cells' windows, and
//!   each cut reads only its window, so a country's tiles are read once however many cells it
//!   has.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::ops::Range;
use std::path::Path;

use teigeodata_core::{E7, Point};
use teigeodata_format::dem::{self, Dem, DemScratch, Grid};
use teigeodata_format::{Bbox, Encoding, Kind, Pack, Section, Tag, Writer};

/// A 1° cell, by the whole degrees of its south-west corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Cell {
    pub(crate) lat: i32,
    pub(crate) lon: i32,
}

impl Cell {
    /// Its pack's component: `dem-n27e085`, `dem-s34w071`.
    pub(crate) fn component(self) -> String {
        let ns = if self.lat >= 0 { 'n' } else { 's' };
        let ew = if self.lon >= 0 { 'e' } else { 'w' };
        format!(
            "dem-{ns}{:02}{ew}{:03}",
            self.lat.unsigned_abs(),
            self.lon.unsigned_abs()
        )
    }
}

/// Tenths of an arc second in half a degree: a tile's centre is at an odd number of half tile
/// sides, so centres are compared in units of 0.05″ against whole degrees of 72,000.
const DEGREE_HALF_UNITS: u64 = 72_000;

/// The cell index from the north (0 for 90°–89° N) of tile row `row` of `g`, by its centre.
fn row_index(g: &Grid, row: u32) -> u64 {
    (2 * u64::from(row) + 1) * g.side() as u64 * u64::from(g.lat_step) / DEGREE_HALF_UNITS
}

/// The cell index from the west (0 for 180°–179° W) of tile column `col` of `g`, by its centre.
fn col_index(g: &Grid, col: u32) -> u64 {
    (2 * u64::from(col) + 1) * g.side() as u64 * u64::from(g.lon_step) / DEGREE_HALF_UNITS
}

/// Runs of consecutive tile rows (or columns) `first..first + count` with the same cell index.
fn runs(first: u32, count: u32, index: impl Fn(u32) -> u64) -> Vec<(u64, Range<u32>)> {
    let mut out: Vec<(u64, Range<u32>)> = Vec::new();
    for t in first..first + count {
        let i = index(t);
        match out.last_mut() {
            Some((j, r)) if *j == i => r.end = t + 1,
            _ => out.push((i, t..t + 1)),
        }
    }
    out
}

/// Each cell's window on each grid of `dem`: tile rows and columns on the global tile grid.
type Windows = BTreeMap<Cell, Vec<(Grid, Range<u32>, Range<u32>)>>;

fn windows(dem: &Dem<'_>) -> Result<Windows, String> {
    let mut out = Windows::new();
    for g in (0..dem.grids()).filter_map(|i| dem.grid(i)) {
        if g.lat_step == 0 || g.lon_step == 0 {
            return Err("a DEM grid with no spacing".into());
        }
        let rows = runs(g.tile_row0, g.tile_rows, |r| row_index(&g, r));
        let cols = runs(g.tile_col0, g.tile_cols, |c| col_index(&g, c));
        for (ri, r) in &rows {
            for (ci, c) in &cols {
                let cell = Cell {
                    lat: 89 - i32::try_from(*ri).map_err(|e| e.to_string())?,
                    lon: i32::try_from(*ci).map_err(|e| e.to_string())? - 180,
                };
                out.entry(cell).or_default().push((g, r.clone(), c.clone()));
            }
        }
    }
    Ok(out)
}

/// A built cell: its component, its DEM section and tile count, and its box.
pub(crate) struct Built {
    pub(crate) cell: Cell,
    pub(crate) body: Vec<u8>,
    pub(crate) tiles: u64,
    pub(crate) bbox: Bbox,
}

/// The cells of `dem`, south-west first by latitude then longitude; a cell with no present tile
/// is left out.
///
/// # Errors
/// A grid with no spacing, or a cell the writer refuses.
pub(crate) fn cut(dem: &Dem<'_>) -> Result<Vec<Built>, String> {
    let mut out = Vec::new();
    for (cell, win) in windows(dem)? {
        let made = dem::cut(dem, |g| {
            win.iter()
                .find(|(w, _, _)| w == g)
                .map(|(_, r, c)| (r.clone(), c.clone()))
        })
        .map_err(|e| format!("{}: {e}", cell.component()))?;
        let Some((body, tiles)) = made else {
            continue;
        };
        let d = Dem::open(&Section::unpacked(Kind::DEM, tiles, &body))
            .map_err(|e| format!("{}: {e}", cell.component()))?;
        let bbox = extent(&d).ok_or_else(|| format!("{}: no extent", cell.component()))?;
        out.push(Built {
            cell,
            body,
            tiles,
            bbox,
        });
    }
    Ok(out)
}

/// The box of every grid of `dem`: its tiles' edges, rounded outwards to 1e-7°.
fn extent(dem: &Dem<'_>) -> Option<Bbox> {
    // 0.1″ is 1e7 / 36000 = 2500 / 9 units of 1e-7°.
    let units = |tenths: u64, up: bool| -> Option<i64> {
        let n = tenths.checked_mul(2500)?;
        i64::try_from(if up { n.div_ceil(9) } else { n / 9 }).ok()
    };
    let (mut s, mut w, mut n, mut e) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for g in (0..dem.grids()).filter_map(|i| dem.grid(i)) {
        let side = g.side() as u64;
        let top = u64::from(g.tile_row0) * side * u64::from(g.lat_step);
        let bottom = u64::from(g.tile_row0 + g.tile_rows) * side * u64::from(g.lat_step);
        let left = u64::from(g.tile_col0) * side * u64::from(g.lon_step);
        let right = u64::from(g.tile_col0 + g.tile_cols) * side * u64::from(g.lon_step);
        n = n.max(900_000_000 - units(top, false)?);
        s = s.min(900_000_000 - units(bottom, true)?);
        w = w.min(units(left, false)? - 1_800_000_000);
        e = e.max(units(right, true)? - 1_800_000_000);
    }
    let clamp = |v: i64, lo: i64, hi: i64| i32::try_from(v.clamp(lo, hi)).ok();
    Some(Bbox {
        min: Point::<E7>::from_units(
            clamp(s, -900_000_000, 900_000_000)?,
            clamp(w, -1_800_000_000, 1_800_000_000)?,
        )?,
        max: Point::<E7>::from_units(
            clamp(n, -900_000_000, 900_000_000)?,
            clamp(e, -1_800_000_000, 1_800_000_000)?,
        )?,
    })
}

/// The pack of `cell`: the parent's manifest (licence, attribution, build ID) with the cell's
/// component and box, and its DEM section.
fn pack(parent: &Pack<'_>, cell: &Built) -> Result<Vec<u8>, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let m = parent.manifest();
    let mut w = Writer::new(m.address(), &cell.cell.component(), m.release()).map_err(e)?;
    for (tag, value) in m.entries() {
        if ![
            Tag::ADDRESS,
            Tag::COMPONENT,
            Tag::RELEASE,
            Tag::BBOX,
            Tag::TZDB,
        ]
        .contains(&tag)
        {
            w.manifest(tag, value).map_err(e)?;
        }
    }
    w.manifest(Tag::BBOX, &cell.bbox.to_bytes()).map_err(e)?;
    w.pack(
        &[(Kind::DEM, Encoding::TABLE, cell.tiles, &cell.body)],
        None,
    )
    .map_err(e)
}

/// The cells read back against the pack's DEM: each opens and passes `check`, together they
/// hold each present tile once, and at every tile's centre the cell holding it reads the pack's
/// height. Returns the tiles checked.
///
/// # Errors
/// The first cell that differs.
pub(crate) fn check(dem: &Dem<'_>, cells: &[Built]) -> Result<u64, String> {
    let (mut want, mut sw) = (0_u64, DemScratch::new());
    let mut opened = Vec::with_capacity(cells.len());
    for c in cells {
        let d = Dem::open(&Section::unpacked(Kind::DEM, c.tiles, &c.body))
            .map_err(|e| format!("{}: {e}", c.cell.component()))?;
        d.check()
            .map_err(|e| format!("{}: {e}", c.cell.component()))?;
        opened.push((c, d));
    }
    let mut got = 0_u64;
    let mut sc = DemScratch::new();
    for (c, d) in &opened {
        for g in (0..d.grids()).filter_map(|i| d.grid(i)) {
            for r in g.tile_row0..g.tile_row0 + g.tile_rows {
                for col in g.tile_col0..g.tile_col0 + g.tile_cols {
                    let t = g.first_tile as usize
                        + (r - g.tile_row0) as usize * g.tile_cols as usize
                        + (col - g.tile_col0) as usize;
                    if d.decode_tile(t, &mut sc).is_none() {
                        continue;
                    }
                    got += 1;
                    let at = centre(&g, r, col)
                        .ok_or_else(|| format!("{}: a tile off the grid", c.cell.component()))?;
                    let (a, b) = (d.elevation(at, &mut sc), dem.elevation(at, &mut sw));
                    if a.is_none() || a != b {
                        return Err(format!(
                            "{}: tile ({r}, {col}) reads {a:?} where the pack reads {b:?}",
                            c.cell.component()
                        ));
                    }
                }
            }
        }
    }
    for g in (0..dem.grids()).filter_map(|i| dem.grid(i)) {
        for t in 0..g.tile_rows as usize * g.tile_cols as usize {
            if dem
                .decode_tile(g.first_tile as usize + t, &mut sw)
                .is_some()
            {
                want += 1;
            }
        }
    }
    if got != want {
        return Err(format!(
            "the cells hold {got} tiles where the pack has {want}"
        ));
    }
    Ok(got)
}

/// The centre of tile `(row, col)` of `g`, to 1e-7°.
fn centre(g: &Grid, row: u32, col: u32) -> Option<Point<E7>> {
    let half = |i: u32, step: u32| (2 * u64::from(i) + 1) * g.side() as u64 * u64::from(step);
    // Half-tenths of an arc second to 1e-7°: × 2500 / 18.
    let lat = i64::try_from(half(row, g.lat_step) * 2500 / 18).ok()?;
    let lon = i64::try_from(half(col, g.lon_step) * 2500 / 18).ok()?;
    Point::<E7>::from_units(
        i32::try_from(900_000_000 - lat).ok()?,
        i32::try_from(lon - 1_800_000_000).ok()?,
    )
}

/// Cuts the DEM of the pack at `file` into cell packs `<cc>-dem-<cell>-<build>.tgd` beside it,
/// after removing that build's earlier cells; checks them; returns the report's line.
///
/// # Errors
/// A pack without a DEM, a cell that fails [`check`], or a file that cannot be written.
pub(crate) fn write(file: &Path, cc: &str, build: &str) -> Result<String, String> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let parent = Pack::open(&bytes).map_err(|e| e.to_string())?;
    let section = parent
        .section(Kind::DEM)
        .ok_or("terrain cells need the pack's DEM")?;
    let dem = Dem::open(&section).map_err(|e| e.to_string())?;
    let cells = cut(&dem)?;
    let tiles = check(&dem, &cells)?;
    let dir = file.parent().ok_or("the pack has no directory")?;
    let (prefix, suffix) = (format!("{cc}-dem-"), format!("-{build}.tgd"));
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&prefix) && name.ends_with(&suffix) {
            fs::remove_file(dir.join(name.as_ref())).map_err(|e| e.to_string())?;
        }
    }
    let mut sizes = Vec::with_capacity(cells.len());
    for c in &cells {
        let packed = pack(&parent, c)?;
        let to = dir.join(format!("{cc}-{}-{build}.tgd", c.cell.component()));
        fs::write(&to, &packed).map_err(|e| format!("{}: {e}", to.display()))?;
        sizes.push(packed.len() as u64);
    }
    let total: u64 = sizes.iter().sum();
    let mut sorted = sizes.clone();
    sorted.sort_unstable();
    let mut line = format!(
        "Terrain cells (D-425): {} cells of 1°, {total} B in all",
        cells.len()
    );
    if let (Some(mid), Some(max)) = (sorted.get(sorted.len() / 2), sorted.last()) {
        let _ = write!(line, ", median {mid} B, largest {max} B");
    }
    let _ = write!(
        line,
        "; {tiles} tiles, each in one cell, every tile's centre reads the pack's height."
    );
    Ok(line)
}

/// `forge dem-cells <cc-places-build.tgd> <build>`: [`write`] for a pack already built.
///
/// # Errors
/// A usage error, or as [`write`].
pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let usage = "usage: forge dem-cells <cc-places-build.tgd> <build>";
    let [pack, build] = args else {
        return Err(usage.into());
    };
    let file = Path::new(pack);
    let cc = file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split('-').next())
        .ok_or(usage)?;
    write(file, cc, build)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::cast_possible_truncation,
        reason = "test code"
    )]

    use teigeodata_format::dem::{
        self, DATUM_EGM2008, Dem, Family, Grid, GridInput, THRESHOLDS, TileOptions,
    };
    use teigeodata_format::{Kind, Section};

    use super::{Cell, check, cut};

    /// A 1″ DEM of 2 × 120 tiles from tile row 1406, column 10125 (about 65° N, 0° E): 120
    /// tiles of 64″ span 2.13°, so the columns fall in three cells.
    fn fine() -> (Vec<u8>, u64) {
        let family = Family::standard();
        let (rows, cols) = (2_u32, 120_u32);
        let mut codes = Vec::new();
        for t in 0..i64::from(rows * cols) {
            let q: Vec<i32> = (0..4096_i64)
                .map(|i| (t * 7 + i % 64 + i / 64) as i32)
                .collect();
            codes.push(
                dem::encode_tile(&q, 6, &family, &THRESHOLDS, &TileOptions::default()).unwrap(),
            );
        }
        // One tile absent.
        let tiles: Vec<Option<&[u8]>> = codes
            .iter()
            .enumerate()
            .map(|(i, c)| (i != 5).then_some(c.as_slice()))
            .collect();
        let grid = Grid {
            tile_row0: 1_406,
            tile_col0: 10_125,
            tile_rows: rows,
            tile_cols: cols,
            lat_step: 10,
            lon_step: 10,
            step_mm: 1_000,
            datum: DATUM_EGM2008,
            source: dem::Source::Nasadem.code(),
            tile_log2: 6,
            first_tile: 0,
        };
        let body = dem::encode(
            &[GridInput {
                grid,
                tiles: &tiles,
            }],
            &family,
            &THRESHOLDS,
        )
        .unwrap();
        (body, u64::from(rows * cols))
    }

    /// D-425: the cells partition the DEM's present tiles, each is named by its south-west
    /// corner, its box covers its tiles, and every tile reads the same height in its cell.
    #[test]
    fn cells_partition_the_dem_and_read_its_heights() {
        let (body, n) = fine();
        let src = Dem::open(&Section::unpacked(Kind::DEM, n, &body)).unwrap();
        let cells = cut(&src).unwrap();
        let names: Vec<String> = cells.iter().map(|c| c.cell.component()).collect();
        // Row 1406 of 64″ tiles: centre at 25.0089° from the north, so 64.99° N.
        assert_eq!(names, ["dem-n64e000", "dem-n64e001", "dem-n64e002"]);
        assert_eq!(check(&src, &cells).unwrap(), 239);
        for c in &cells {
            assert!(c.bbox.min.lat() < 650_000_000 && c.bbox.max.lat() > 640_000_000);
            let lon0 = c.cell.lon * 10_000_000;
            // A box reaches past its degree lines by at most one tile (64″ = 0.0178°).
            assert!(c.bbox.min.lon() >= lon0 - 178_000 && c.bbox.max.lon() <= lon0 + 10_178_000);
        }
        // A wrong height is caught.
        let mut bad = cut(&src).unwrap();
        let other = cut(&src).unwrap();
        bad[0].body.clone_from(&other[1].body);
        bad[0].tiles = other[1].tiles;
        assert!(check(&src, &bad).is_err());
    }

    #[test]
    fn a_cell_is_named_by_its_south_west_corner() {
        assert_eq!(Cell { lat: 27, lon: 85 }.component(), "dem-n27e085");
        assert_eq!(Cell { lat: -34, lon: -71 }.component(), "dem-s34w071");
        assert_eq!(Cell { lat: -1, lon: -1 }.component(), "dem-s01w001");
    }
}
