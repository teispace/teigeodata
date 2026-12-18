//! Terrain at any point (D-192): `elevation_at` answers from the first layer whose DEM has
//! samples around the point, falls through layers whose DEM does not, reads as the DEM reader
//! does, and refuses a layer whose DEM is not installed. Where no fine DEM answers, the coarse
//! grid does (D-225), and the answer states its spacing. Where no DEM answers,
//! `elevation_or_place` gives the stored height of the nearest place within its radius (TG-38).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    reason = "tests: failures panic with their message; values are small; short names for a model, an engine and a point"
)]

mod common;

use teigeodata_core::{E6, E7, Point};
use teigeodata_engine::{
    Component, Components, Datum, DemSource, Elevation, Engine, Error, Layer, LayerOptions,
    PLACE_HEIGHT_RADIUS_M, Scratch, Verify,
};
use teigeodata_format::component::Parts;
use teigeodata_format::dem::{
    self, DATUM_EGM2008, Dem, DemScratch, Family, Grid, GridInput, THRESHOLDS, TileOptions,
};
use teigeodata_format::{Encoding, Kind, Pack, Part, Writer};

/// Tile row and column of the global 64-sample tile grid near 28° N, 84° E.
const ROW0: u32 = 3_496;
const COL0: u32 = 14_400;

/// A DEM pack at `address`, made from NASADEM when the address names a part (`np-p4`) and
/// from Copernicus GLO-30 otherwise, of one grid of 1 × `cols` tiles at (`ROW0`, `COL0`), tile `c` at height
/// `base + c·100 m` sloping east, `absent` tiles left out.
fn dem_pack(address: &str, cols: u32, base: i32, absent: &[u32]) -> Vec<u8> {
    let family = Family::standard();
    let codes: Vec<Option<Vec<u8>>> = (0..cols)
        .map(|c| {
            (!absent.contains(&c)).then(|| {
                let q: Vec<i32> = (0..4096)
                    .map(|i| base / 2 + 50 * c.cast_signed() + (i % 64) / 8)
                    .collect();
                dem::encode_tile(&q, 6, &family, &THRESHOLDS, &TileOptions::default()).unwrap()
            })
        })
        .collect();
    let tiles: Vec<Option<&[u8]>> = codes.iter().map(Option::as_deref).collect();
    let grid = Grid {
        tile_row0: ROW0,
        tile_col0: COL0,
        tile_rows: 1,
        tile_cols: cols,
        lat_step: 10,
        lon_step: 10,
        step_mm: 2_000,
        datum: DATUM_EGM2008,
        source: if address.contains('-') {
            dem::Source::Nasadem.code()
        } else {
            dem::Source::CopernicusGlo30.code()
        },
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
    Writer::new(address, "places", "2026.11.0")
        .unwrap()
        .pack(
            &[(Kind::DEM, Encoding::TABLE, u64::from(cols), &body)],
            None,
        )
        .unwrap()
}

/// A point inside tile column `c`, at sample (10.5, 20.25) of it.
fn at(c: u32) -> Point<E7> {
    let r = f64::from(ROW0) * 64.0 + 10.5;
    let col = f64::from(COL0 + c) * 64.0 + 20.25;
    let lat = 90.0 - r / 3600.0;
    let lon = -180.0 + col / 3600.0;
    Point::<E7>::from_units((lat * 1e7).round() as i32, (lon * 1e7).round() as i32).unwrap()
}

/// What the DEM reader alone gives at `p`.
fn direct(bytes: &[u8], p: Point<E7>) -> Option<f64> {
    let pack = Pack::open(bytes).unwrap();
    let s = pack.section(Kind::DEM).unwrap();
    Dem::open(&s).unwrap().elevation(p, &mut DemScratch::new())
}

fn layer(bytes: Vec<u8>, installed: Option<Components>) -> Layer {
    let options = LayerOptions {
        installed,
        verify: Verify::Lazy,
        ..LayerOptions::default()
    };
    Layer::from_bytes(bytes, options).unwrap()
}

#[test]
fn heights_come_from_the_first_layer_with_terrain_there() {
    // The upper layer (a province, more specific) has tiles 0 and 2 (1 absent); the lower
    // one (the country) 0–3, 2,000 m higher.
    let upper = dem_pack("np-p4", 3, 500, &[1]);
    let lower = dem_pack("np", 4, 2_500, &[]);
    let mut e = Engine::new();
    e.add(layer(upper.clone(), None));
    e.add(layer(lower.clone(), None));
    let mut s = Scratch::default();
    let ids: Vec<_> = e.layers().map(Layer::id).collect();
    // Each height says where it came from: the answering layer's product, spacing and datum.
    for c in [0, 2] {
        let got = e.elevation_at(at(c), &mut s).unwrap().unwrap();
        assert_eq!(Some(got.meters), direct(&upper, at(c)), "tile {c}");
        assert!(got.meters < 1_000.0);
        assert_eq!(got.source, Some(DemSource::Nasadem));
        assert_eq!(got.layer, ids[0]);
    }
    // Absent above, present below; beyond the upper grid; beyond both.
    for c in [1, 3] {
        let got = e.elevation_at(at(c), &mut s).unwrap().unwrap();
        assert_eq!(Some(got.meters), direct(&lower, at(c)), "tile {c}");
        assert!(got.meters > 2_500.0);
        assert_eq!(got.source, Some(DemSource::CopernicusGlo30));
        assert_eq!((got.datum, got.layer), (Datum::Egm2008, ids[1]));
        // 1″ of latitude.
        assert!(
            (got.resolution_m - 30.92).abs() < 0.01,
            "{}",
            got.resolution_m
        );
    }
    assert_eq!(e.elevation_at(at(9), &mut s).unwrap(), None);
    // The same answers again from the warm scratch, alternating layers.
    for c in [0, 1, 2, 3, 0] {
        let want = if c % 2 == 0 {
            direct(&upper, at(c))
        } else {
            direct(&lower, at(c))
        };
        assert_eq!(
            e.elevation_at(at(c), &mut s).unwrap().map(|h| h.meters),
            want
        );
    }
}

#[test]
fn a_dem_that_is_not_installed_is_named() {
    let bytes = dem_pack("np", 2, 500, &[]);
    let mut e = Engine::new();
    let without = Components::of(&[Component::Point]);
    e.add(layer(bytes, Some(without)));
    match e.elevation_at(at(0), &mut Scratch::default()) {
        Err(Error::MissingComponent { component, .. }) => assert_eq!(component, Component::Dem),
        other => panic!("{other:?}"),
    }
}

/// The DEM section of a pack from [`dem_pack`].
fn dem_body(pack: &[u8]) -> (Vec<u8>, u64) {
    let p = Pack::open(pack).unwrap();
    let s = p.section(Kind::DEM).unwrap();
    (s.bytes().to_vec(), s.item_count())
}

/// A pack with the given DEM and coarse sections (either may be left out).
fn terrain_pack(fine: Option<&(Vec<u8>, u64)>, coarse: Option<&(Vec<u8>, u64)>) -> Vec<u8> {
    let mut sections: Vec<(Kind, Encoding, u64, &[u8])> = Vec::new();
    if let Some((b, n)) = fine {
        sections.push((Kind::DEM, Encoding::TABLE, *n, b));
    }
    if let Some((b, n)) = coarse {
        sections.push((Kind::DEM_COARSE, Encoding::TABLE, *n, b));
    }
    Writer::new("np", "places", "2026.11.0")
        .unwrap()
        .pack(&sections, None)
        .unwrap()
}

/// What the coarse reader alone gives at `p`.
fn coarse_direct(body: &(Vec<u8>, u64), p: Point<E7>) -> Option<f64> {
    let s = teigeodata_format::Section::unpacked(Kind::DEM_COARSE, body.1, &body.0);
    Dem::open(&s).unwrap().elevation(p, &mut DemScratch::new())
}

/// D-225: the fine DEM answers where installed and present; the coarse grid where it is not
/// installed, absent there, or not in the pack; each answer states its spacing.
#[test]
fn the_coarse_grid_answers_where_no_fine_dem_does() {
    let fine = dem_body(&dem_pack("np", 4, 1_500, &[1]));
    // The coarse grid of the whole DEM, 4″ cells.
    let whole = dem_body(&dem_pack("np", 4, 1_500, &[]));
    let c = dem::Coarse {
        factor: 4,
        step_mm: 2_000,
        tile_log2: 4,
        pick: false,
    };
    let src = Dem::open(&teigeodata_format::Section::unpacked(
        Kind::DEM,
        whole.1,
        &whole.0,
    ))
    .unwrap();
    let coarse = dem::coarsen(
        &src,
        c,
        &Family::standard(),
        &THRESHOLDS,
        &TileOptions::default(),
    )
    .unwrap()
    .unwrap();
    let both = terrain_pack(Some(&fine), Some(&coarse));
    let fine_m = 30.92;
    let coarse_m = 4.0 * 30.92;
    let near = |r: f64, want: f64| (r - want).abs() < 0.05;
    let mut s = Scratch::default();
    let ask = |installed: Option<Components>, bytes: &[u8], c: u32, s: &mut Scratch| {
        let mut e = Engine::new();
        e.add(layer(bytes.to_vec(), installed));
        e.elevation_at(at(c), s)
    };
    // Both installed: the fine DEM where it has samples, the coarse grid in its absent tile.
    let h = ask(None, &both, 0, &mut s).unwrap().unwrap();
    assert!(near(h.resolution_m, fine_m), "{}", h.resolution_m);
    assert_eq!(Some(h.meters), direct(&both, at(0)));
    let h = ask(None, &both, 1, &mut s).unwrap().unwrap();
    assert!(near(h.resolution_m, coarse_m), "{}", h.resolution_m);
    assert_eq!(Some(h.meters), coarse_direct(&coarse, at(1)));
    assert_eq!(h.source, Some(DemSource::CopernicusGlo30));
    // The coarse sample is its cell's mean: near the fine height, not equal to it.
    let fine_there = direct(&terrain_pack(Some(&whole), None), at(1)).unwrap();
    assert!(
        (h.meters - fine_there).abs() < 10.0,
        "{} vs {fine_there}",
        h.meters
    );
    // Only the coarse grid installed: it answers everywhere it has samples.
    let only = Some(Components::of(&[Component::DemCoarse]));
    for c in 0..4 {
        let h = ask(only, &both, c, &mut s).unwrap().unwrap();
        assert!(near(h.resolution_m, coarse_m));
        assert_eq!(Some(h.meters), coarse_direct(&coarse, at(c)));
    }
    // Only the fine DEM installed: its absent tile has no terrain.
    let fine_only = Some(Components::of(&[Component::Dem]));
    let h = ask(fine_only, &both, 0, &mut s).unwrap().unwrap();
    assert!(near(h.resolution_m, fine_m));
    assert_eq!(ask(fine_only, &both, 1, &mut s).unwrap(), None);
    // A pack with only the coarse grid.
    let coarse_pack = terrain_pack(None, Some(&coarse));
    let h = ask(None, &coarse_pack, 2, &mut s).unwrap().unwrap();
    assert!(near(h.resolution_m, coarse_m));
    // Neither installed: the fine DEM is named.
    let none = Some(Components::of(&[Component::Point]));
    match ask(none, &both, 0, &mut s) {
        Err(Error::MissingComponent { component, .. }) => assert_eq!(component, Component::Dem),
        other => panic!("{other:?}"),
    }
    // Outside both grids: nothing, and no error.
    assert_eq!(ask(only, &both, 9, &mut s).unwrap(), None);
}

/// D-423: a pack's terrain tiers answer where its DEM is not installed, from the one tier
/// chosen (the finest without a choice), each answer stating its spacing; the tier's height is
/// the DEM's own post where the point is on one, bilinear between posts elsewhere.
#[test]
fn a_terrain_tier_answers_where_the_dem_is_not_installed() {
    let whole = dem_body(&dem_pack("np", 4, 1_500, &[]));
    let src = Dem::open(&teigeodata_format::Section::unpacked(
        Kind::DEM,
        whole.1,
        &whole.0,
    ))
    .unwrap();
    let tier = |factor: u32| {
        let c = dem::Coarse {
            factor,
            step_mm: 2_000,
            tile_log2: 6,
            pick: true,
        };
        dem::coarsen(
            &src,
            c,
            &Family::standard(),
            &THRESHOLDS,
            &TileOptions::default(),
        )
        .unwrap()
        .unwrap()
    };
    let (two, three) = (tier(2), tier(3));
    let bytes = Writer::new("np", "places", "2026.12.0")
        .unwrap()
        .pack_parts(
            &[
                (Kind::DEM, Part::BASE, Encoding::TABLE, whole.1, &whole.0),
                (Kind::DEM_TIERS, Part::BASE, Encoding::TABLE, two.1, &two.0),
                (
                    Kind::DEM_TIERS,
                    Part(30),
                    Encoding::TABLE,
                    three.1,
                    &three.0,
                ),
            ],
            None,
        )
        .unwrap();
    let near = |r: f64, want: f64| (r - want).abs() < 0.05;
    let ask = |installed: Option<Components>, parts: Parts, c: u32, s: &mut Scratch| {
        let options = LayerOptions {
            installed,
            installed_parts: parts,
            verify: Verify::Lazy,
            ..LayerOptions::default()
        };
        let mut e = Engine::new();
        e.add(Layer::from_bytes(bytes.clone(), options).unwrap());
        e.elevation_at(at(c), s)
    };
    let mut s = Scratch::default();
    let tiers = Some(Components::of(&[Component::DemTiers]));
    let fine = direct(&bytes, at(2)).unwrap();
    // The DEM installed: it answers first.
    let h = ask(None, Parts::ALL, 2, &mut s).unwrap().unwrap();
    assert!(near(h.resolution_m, 30.92), "{}", h.resolution_m);
    // Only the tiers: the finest without a choice, 2″, within a few metres of the DEM.
    let h = ask(tiers, Parts::ALL, 2, &mut s).unwrap().unwrap();
    assert!(near(h.resolution_m, 2.0 * 30.92), "{}", h.resolution_m);
    assert!((h.meters - fine).abs() < 20.0, "{} vs {fine}", h.meters);
    // 3″ chosen: that tier.
    let h = ask(tiers, Parts::ALL.terrain(Part(30)), 2, &mut s)
        .unwrap()
        .unwrap();
    assert!(near(h.resolution_m, 3.0 * 30.92), "{}", h.resolution_m);
    // Neither the DEM nor the tiers installed: the DEM is named.
    let none = Some(Components::of(&[Component::Point]));
    match ask(none, Parts::ALL, 2, &mut s) {
        Err(Error::MissingComponent { component, .. }) => assert_eq!(component, Component::Dem),
        other => panic!("{other:?}"),
    }
    // A tier chosen that the pack lacks, and no DEM installed: the DEM is named, so the app
    // knows what to install.
    match ask(tiers, Parts::ALL.terrain(Part(50)), 2, &mut s) {
        Err(Error::MissingComponent { component, .. }) => assert_eq!(component, Component::Dem),
        other => panic!("{other:?}"),
    }
}

/// A DEM pack of `cols` tiles of noise, large enough (over 1 MiB) for `BLOCK_HASHES`.
fn noisy_dem(cols: u32) -> Vec<u8> {
    let family = Family::standard();
    let mut seed = 0x9e37_79b9_u32;
    let codes: Vec<Vec<u8>> = (0..cols)
        .map(|c| {
            let q: Vec<i32> = (0..4096)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    500 + c.cast_signed() + (seed >> 20).cast_signed()
                })
                .collect();
            dem::encode_tile(&q, 6, &family, &THRESHOLDS, &TileOptions::default()).unwrap()
        })
        .collect();
    let tiles: Vec<Option<&[u8]>> = codes.iter().map(|c| Some(c.as_slice())).collect();
    let grid = Grid {
        tile_row0: ROW0,
        tile_col0: COL0,
        tile_rows: 1,
        tile_cols: cols,
        lat_step: 10,
        lon_step: 10,
        step_mm: 2_000,
        datum: DATUM_EGM2008,
        source: dem::Source::CopernicusGlo30.code(),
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
    Writer::new("np", "places", "2026.11.0")
        .unwrap()
        .pack(
            &[(Kind::DEM, Encoding::TABLE, u64::from(cols), &body)],
            None,
        )
        .unwrap()
}

#[test]
fn a_large_dem_is_checked_a_tile_at_a_time() {
    // D-235: the first height checks the DEM's head and the tiles it reads, not every tile; a
    // corrupt tile fails the heights that read it, every time, and no other.
    let good = noisy_dem(200);
    let pack = Pack::open(&good).unwrap();
    assert!(
        pack.section(Kind::BLOCK_HASHES).is_some(),
        "the DEM must be block-covered"
    );
    let s = pack.section(Kind::DEM).unwrap();
    let payload = Dem::open(&s).unwrap().payload_range(s.bytes()).unwrap();
    assert!(payload.len() > 1 << 20, "{} bytes", payload.len());
    let start = s.bytes().as_ptr().addr() - good.as_ptr().addr();
    let mut bad = good.clone();
    bad[start + payload.start + payload.len() / 2] ^= 0x10;
    let mut e = Engine::new();
    e.add(layer(bad, None));
    let mut sc = Scratch::default();
    // A tile far from the flipped byte reads as the good pack does.
    let far = e.elevation_at(at(0), &mut sc).unwrap().unwrap();
    assert!((far.meters - direct(&good, at(0)).unwrap()).abs() < 1e-9);
    let failing: Vec<u32> = (0..200)
        .filter(|&c| matches!(e.elevation_at(at(c), &mut sc), Err(Error::Integrity { .. })))
        .collect();
    assert!(!failing.is_empty() && failing.len() < 10, "{failing:?}");
    let c = failing[0];
    assert!(matches!(
        e.elevation_at(at(c), &mut sc),
        Err(Error::Integrity { .. })
    ));
    // A corrupt head (outside the payload) fails the first height anywhere.
    let mut head = good.clone();
    head[start + payload.start - 3] ^= 0x10;
    let mut h = Engine::new();
    h.add(layer(head, None));
    assert!(matches!(
        h.elevation_at(at(0), &mut sc),
        Err(Error::Integrity { .. })
    ));
}

/// The stored height and distance of the place nearest `q` with one within the radius, from
/// every row of `m`: the brute force `elevation_or_place` must agree with.
fn nearest_height(m: &common::Model, q: Point<E7>) -> Option<(i16, f64)> {
    let q = q.to_e6();
    m.points
        .iter()
        .zip(&m.elevations)
        .filter_map(|(p, h)| Some((h.as_ref().copied()?, meters(q, *p))))
        .filter(|&(_, d)| d <= PLACE_HEIGHT_RADIUS_M)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn meters(a: Point<E6>, b: Point<E6>) -> f64 {
    teigeodata_format::place_index::meters_between(
        a.lat_degrees(),
        a.lon_degrees(),
        b.lat_degrees(),
        b.lon_degrees(),
    )
}

/// Property: where no DEM answers, the height is the nearest place's with one within
/// `PLACE_HEIGHT_RADIUS_M`, its distance stated, and `None` beyond: on points at places,
/// jittered up to about 1.1 km off them, and anywhere in the country.
#[test]
fn without_terrain_the_nearest_place_height_answers_within_the_radius() {
    let m = common::synthetic(2_000, 5);
    let mut e = Engine::new();
    e.add(layer(m.encode(), None));
    let mut s = Scratch::default();
    let mut r = common::Rng(0x9e37_79b9);
    let (mut placed, mut none) = (0, 0);
    for i in 0..3_000 {
        let q = if i % 3 == 2 {
            let lat = common::SOUTH
                + r.below(u64::from((common::NORTH - common::SOUTH).cast_unsigned())) as i32;
            let lon = common::WEST
                + r.below(u64::from((common::EAST - common::WEST).cast_unsigned())) as i32;
            Point::<E7>::from_units(lat, lon).unwrap()
        } else {
            let p = m.points[r.below(m.points.len() as u64) as usize].to_e7();
            let jitter = |r: &mut common::Rng| (r.below(200_001) as i32 - 100_000) * (i % 3);
            Point::<E7>::from_units(p.lat() + jitter(&mut r), p.lon() + jitter(&mut r)).unwrap()
        };
        assert_eq!(e.elevation_at(q, &mut s).unwrap(), None);
        let got = e.elevation_or_place(q, &mut s).unwrap();
        match (got, nearest_height(&m, q)) {
            (Some(Elevation::Place(p)), Some((h, d))) => {
                assert_eq!(p.meters, h, "{q:?}");
                assert!(
                    (p.distance_m - d).abs() < 1e-6,
                    "{q:?}: {} vs {d}",
                    p.distance_m
                );
                assert_eq!(e.elevation(&p.place).unwrap(), Some(h));
                assert!(p.distance_m <= PLACE_HEIGHT_RADIUS_M);
                assert_eq!(got.unwrap().meters(), f64::from(h));
                placed += 1;
            }
            (None, None) => none += 1,
            (got, want) => panic!("{q:?}: {got:?}, want {want:?}"),
        }
    }
    assert!(placed > 1_000 && none > 500, "{placed} placed, {none} none");
}

/// A DEM answers first; a place's height stands in where the DEM has no terrain or is not
/// installed, and a missing DEM is named only where no place answers instead.
#[test]
fn terrain_answers_first_and_a_missing_dem_is_named_only_without_a_place() {
    let m = common::synthetic(2_000, 5);
    let settlement = m
        .points
        .iter()
        .zip(&m.elevations)
        .find_map(|(p, h)| h.map(|h| (p.to_e7(), h)))
        .unwrap();
    let mut e = Engine::new();
    e.add(layer(dem_pack("np", 2, 500, &[]), None));
    e.add(layer(m.encode(), None));
    let mut s = Scratch::default();
    for c in [0, 1] {
        let terrain = e.elevation_at(at(c), &mut s).unwrap().unwrap();
        assert_eq!(
            e.elevation_or_place(at(c), &mut s).unwrap(),
            Some(Elevation::Terrain(terrain))
        );
    }
    let place = |e: &Engine, s: &mut Scratch| match e.elevation_or_place(settlement.0, s) {
        Ok(Some(Elevation::Place(p))) => (p.meters, p.distance_m),
        other => panic!("{other:?}"),
    };
    assert_eq!(place(&e, &mut s), (settlement.1, 0.0));

    // The DEM not installed: the place answers; where none is near, the DEM is named.
    let mut e = Engine::new();
    let point = Components::of(&[Component::Point]);
    e.add(layer(dem_pack("np", 2, 500, &[]), Some(point)));
    e.add(layer(m.encode(), None));
    assert_eq!(place(&e, &mut s), (settlement.1, 0.0));
    let empty = Point::<E7>::from_units(-450_000_000, -1_400_000_000).unwrap();
    match e.elevation_or_place(empty, &mut s) {
        Err(Error::MissingComponent { component, .. }) => assert_eq!(component, Component::Dem),
        other => panic!("{other:?}"),
    }

    // Places whose heights are not installed are passed over.
    let mut e = Engine::new();
    e.add(layer(m.encode(), Some(point)));
    assert_eq!(e.elevation_or_place(settlement.0, &mut s).unwrap(), None);
}
