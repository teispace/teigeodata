//! `Engine::label_at` and `Engine::distinguish` (TG-39, TG-41, D-406): the label a person
//! would say for a point, and the fewest ancestors that tell rows of one name apart.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::needless_range_loop,
    reason = "tests: failures panic with their message; values are small"
)]

mod common;

use common::{EAST, Model, NORTH, Rng, SOUTH, WEST, synthetic};
use teigeodata_core::{E6, E7, PlaceKind, Point};
use teigeodata_engine::{
    Engine, LabelBasis, Layer, LayerOptions, Place, SETTLEMENT_RADIUS_M, Scratch,
};

fn engine(m: &Model) -> Engine {
    let mut e = Engine::new();
    e.add(Layer::from_bytes(m.encode(), LayerOptions::default()).unwrap());
    e
}

fn name(e: &Engine, p: &Place) -> String {
    let mut buf = [0_u8; 1024];
    e.name(p, &mut buf).unwrap().unwrap_or_default().to_owned()
}

/// Points on and just off the settlements, and anywhere in the box.
fn points(m: &Model, r: &mut Rng, n: usize) -> Vec<Point<E6>> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i % 2 == 0 {
            let p = m.points[r.below(m.points.len() as u64) as usize];
            // Up to about 1.1 km off, so both sides of the 750 m radius are hit.
            let dl = r.below(20_001) as i32 - 10_000;
            let dn = r.below(20_001) as i32 - 10_000;
            out.push(
                Point::<E6>::from_units(
                    (p.lat() + dl).clamp(SOUTH / 10 + 1, NORTH / 10 - 1),
                    (p.lon() + dn).clamp(WEST / 10 + 1, EAST / 10 - 1),
                )
                .unwrap(),
            );
        } else {
            let lat = SOUTH + 1 + r.below((NORTH - SOUTH - 2) as u64) as i32;
            let lon = WEST + 1 + r.below((EAST - WEST - 2) as u64) as i32;
            out.push(Point::<E7>::from_units(lat, lon).unwrap().to_e6());
        }
    }
    out
}

/// Every answer keeps the rules: the context is the named units holding the point, coarse to
/// fine, without the label; a settlement label is the nearest named settlement within its
/// radius; a unit label is the finest named unit, and only when no settlement is that close.
#[test]
fn a_label_is_the_settlement_a_person_stands_in_else_the_finest_named_unit() {
    let m = synthetic(400, 11);
    let e = engine(&m);
    let mut s = Scratch::default();
    let mut r = Rng(0x1abe1);
    let (mut settled, mut united) = (0, 0);
    for at in points(&m, &mut r, 400) {
        let got = e
            .label_at(at, &mut s)
            .unwrap()
            .expect("the country holds every point");
        let mut units = Vec::new();
        e.admin_at(at.to_e7(), &mut s, &mut units).unwrap();
        assert!(!got.context.contains(&got.label));
        let expect: Vec<Place> = units
            .iter()
            .copied()
            .filter(|u| u.id != got.label.id)
            .collect();
        match got.basis {
            LabelBasis::Settlement => {
                settled += 1;
                assert_eq!(got.label.kind, Some(PlaceKind::Settlement));
                assert!(got.meters <= SETTLEMENT_RADIUS_M, "{}", got.meters);
                let mut near = Vec::new();
                e.within_radius(at, SETTLEMENT_RADIUS_M, 64, &mut s, &mut near)
                    .unwrap();
                let first = near
                    .iter()
                    .find(|n| n.place.kind == Some(PlaceKind::Settlement))
                    .unwrap();
                assert_eq!(first.place.id, got.label.id);
                assert_eq!(got.context, expect);
            }
            LabelBasis::Unit => {
                united += 1;
                let mut near = Vec::new();
                e.within_radius(at, SETTLEMENT_RADIUS_M, 64, &mut s, &mut near)
                    .unwrap();
                assert!(
                    near.iter()
                        .all(|n| n.place.kind != Some(PlaceKind::Settlement))
                );
                assert_eq!(Some(&got.label), units.last());
                assert_eq!(got.context, expect);
            }
            LabelBasis::Nearest | _ => panic!("an outline holds every point: {got:?}"),
        }
    }
    assert!(
        settled > 20 && united > 20,
        "{settled} settled, {united} by unit"
    );
}

/// A unit whose name is a code (a ward "Kathmandu-1") is never the label nor in the context:
/// the next named unit up answers instead.
#[test]
fn a_unit_named_by_a_code_is_skipped() {
    let mut m = synthetic(200, 5);
    for (row, (&kind, &level)) in m.kinds.iter().zip(&m.levels).enumerate() {
        if kind == PlaceKind::Admin && level == 1 {
            m.names[row][0].text = format!("Ward-{}", row % 9 + 1);
        }
    }
    let e = engine(&m);
    let mut s = Scratch::default();
    let mut r = Rng(7);
    let mut by_unit = 0;
    for at in points(&m, &mut r, 200) {
        let got = e.label_at(at, &mut s).unwrap().unwrap();
        assert!(
            !name(&e, &got.label).contains("Ward"),
            "{}",
            name(&e, &got.label)
        );
        assert!(got.context.iter().all(|u| !name(&e, u).contains("Ward")));
        if got.basis == LabelBasis::Unit {
            by_unit += 1;
            assert_eq!(got.label.kind, Some(PlaceKind::Country));
        }
    }
    assert!(by_unit > 10, "{by_unit}");
}

/// For rows sharing names, `distinguish` gives each row the fewest ancestors after which no
/// other row reads the same; one more ancestor less and some other row would.
#[test]
fn distinguish_gives_the_fewest_ancestors_that_tell_rows_apart() {
    let m = synthetic(600, 23);
    let e = engine(&m);
    // Every place, so shared names (a quarter of the settlements) meet across districts.
    let mut places = Vec::new();
    for row in 0..m.ids.len() {
        if let Some(p) = e.get(m.ids[row]).unwrap() {
            places.push(p);
        }
    }
    let mut out = Vec::new();
    e.distinguish(&places, &mut out).unwrap();
    assert_eq!(out.len(), places.len());
    let read = |i: usize, depth: usize| -> Vec<String> {
        let mut v = vec![name(&e, &places[i])];
        v.extend(out[i].iter().take(depth).map(|a| name(&e, a)));
        v
    };
    let full = |i: usize| -> Vec<String> {
        let mut up = Vec::new();
        e.ancestors(&places[i], &mut up).unwrap();
        let mut v = vec![name(&e, &places[i])];
        v.extend(up.iter().map(|a| name(&e, a)));
        v
    };
    let mut told = 0;
    for i in 0..places.len() {
        let mine = read(i, out[i].len());
        for j in (0..places.len()).filter(|&j| j != i) {
            let theirs: Vec<String> = full(j).into_iter().take(mine.len()).collect();
            if mine == theirs {
                // Only rows alike up to the root may still read the same.
                assert_eq!(full(i), full(j), "{mine:?}");
            }
        }
        if let Some(less) = out[i].len().checked_sub(1) {
            told += 1;
            let shorter = read(i, less);
            assert!(
                (0..places.len()).filter(|&j| j != i).any(|j| full(j)
                    .into_iter()
                    .take(shorter.len())
                    .eq(shorter.iter().cloned())),
                "{shorter:?} already told row {i} apart"
            );
        }
    }
    assert!(told > 10, "{told} rows needed an ancestor");
}
