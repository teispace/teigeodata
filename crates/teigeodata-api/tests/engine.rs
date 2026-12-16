//! The `Engine` handle over a synthetic pack (the engine's own test model): every query as a
//! blob, its errors typed, and queries from many threads while packs are added (D-274).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "tests: failures panic with their message; the parity test reads the whole file"
)]
#![cfg(feature = "components")]

#[path = "../../teigeodata-engine/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::synthetic;
use teigeodata_api::{
    Blob, Engine, ErrorCode, LIMIT_MAX, Load, OpenOptions, SearchOptions, Verify,
};
use teigeodata_blob::{Reader, View};

fn strings(blob: &Blob, name: &str) -> Vec<Option<String>> {
    let r = Reader::new(blob.as_bytes()).unwrap();
    let nulls = r.nulls(name);
    let null = |i: usize| nulls.is_some_and(|n| n.is_null(i));
    match r.column(name) {
        Some(View::Utf8(s)) => (0..r.rows())
            .map(|i| (!null(i)).then(|| s.get(i).unwrap().to_owned()))
            .collect(),
        Some(View::Dict(d)) => (0..r.rows())
            .map(|i| (!null(i)).then(|| d.get(i).unwrap().to_owned()))
            .collect(),
        _ => panic!("{name} is not a string column"),
    }
}

fn f64s(blob: &Blob, name: &str) -> Vec<f64> {
    let r = Reader::new(blob.as_bytes()).unwrap();
    let Some(View::F64(v)) = r.column(name) else {
        panic!("{name}")
    };
    v.f64s().collect()
}

fn rows(blob: &Blob) -> usize {
    Reader::new(blob.as_bytes()).unwrap().rows()
}

/// The synthetic country's row (rows are in Hilbert order, so not the first).
fn country(model: &common::Model) -> usize {
    model
        .kinds
        .iter()
        .position(|k| *k == teigeodata_core::PlaceKind::Country)
        .unwrap()
}

/// The bindings' fixture model: the synthetic country, coded `NP`, with postal codes in an
/// admin-aligned scheme `np`: district `d` (by row) has the area code `1060d` and the ward
/// code `1060d01`.
fn fixture() -> common::Model {
    use teigeodata_engine::CodeKind;
    use teigeodata_format::components::{PopulationSource, encode_populations};
    use teigeodata_format::postal::{self, Code, Rule};
    let mut model = synthetic(60, 5);
    let row = u32::try_from(country(&model)).unwrap();
    model.iso = vec![(row, "NP".parse().unwrap())];
    let rules = [Rule {
        name: "np".into(),
        admin_aligned: true,
        ignore: " -".into(),
        templates: vec!["99999".into(), "9999999".into()],
        ..Rule::default()
    }];
    let districts = model.admin.as_ref().unwrap().rows[1..].to_vec();
    let code = |text: String, place, kind| Code {
        scheme: "np".into(),
        code: text,
        place,
        kind,
        valid_from: None,
        valid_to: None,
        redirect: None,
    };
    let codes: Vec<Code> = districts
        .iter()
        .enumerate()
        .flat_map(|(d, &place)| {
            [
                code(format!("1060{d}"), place, CodeKind::Area),
                code(format!("1060{d}01"), place, CodeKind::Part),
            ]
        })
        .collect();
    let places = u32::try_from(model.ids.len()).unwrap();
    let body = postal::encode(&rules, &codes, places, true).unwrap();
    model
        .raw
        .push((teigeodata_format::Kind::POSTAL, codes.len() as u64, body));
    // The country's stated population and each district's modelled one (D-351).
    let mut people = vec![None; model.ids.len()];
    people[row as usize] = Some((COUNTRY_PEOPLE, PopulationSource::Stated));
    for (d, &place) in districts.iter().enumerate() {
        people[place as usize] = Some((1_000 * (d as u32 + 1), PopulationSource::Modelled));
    }
    let body = encode_populations(&people).unwrap().unwrap();
    model.raw.push((
        teigeodata_format::Kind::COMPONENTS,
        people.len() as u64,
        body,
    ));
    model
}

/// The fixture country's population.
const COUNTRY_PEOPLE: u32 = 29_164_578;

fn open() -> (Engine, common::Model) {
    let model = synthetic(400, 11);
    let engine = Engine::new();
    assert_eq!(engine.layers(), 0);
    assert_eq!(engine.open_bytes(&model.encode()), Ok(0));
    (engine, model)
}

/// A pack opened from its head and its point, names and search sections alone answers a
/// search as the whole pack does (D-370); a section moved by a byte is refused as corrupt.
#[test]
fn a_pack_from_its_head_and_sections_answers_as_the_whole() {
    use teigeodata_format::Pack;
    use teigeodata_format::component::Component;
    let model = synthetic(400, 11);
    let bytes = model.encode();
    let whole = Engine::new();
    whole.open_bytes(&bytes).unwrap();
    let pack = Pack::open(&bytes).unwrap();
    let base = bytes.as_ptr() as usize;
    let kept = [Component::Point, Component::Names, Component::Search];
    let mut first = bytes.len();
    let mut sections = Vec::new();
    for s in pack.sections() {
        let at = s.bytes().as_ptr() as usize - base;
        first = first.min(at);
        if Component::of(s.kind()).is_some_and(|c| kept.contains(&c)) {
            sections.push((at as u64, Box::<[u8]>::from(s.bytes())));
        }
    }
    let options = OpenOptions {
        components: "point,names,search".into(),
        verify: Verify::Eager,
        ..OpenOptions::default()
    };
    let part = Engine::new();
    let head = &bytes[..first];
    let len = bytes.len() as u64;
    assert_eq!(
        part.open_sections(head, len, sections.clone(), &options),
        Ok(0)
    );
    let id = model.ids[7].to_string();
    let name = strings(&whole.get(&id).unwrap(), "name")[0]
        .clone()
        .unwrap();
    assert_ne!(rows(&whole.search(&name, 5).unwrap()), 0);
    for q in [name.as_str(), "zz"] {
        assert_eq!(
            strings(&part.search(q, 5).unwrap(), "id"),
            strings(&whole.search(q, 5).unwrap(), "id"),
            "{q}"
        );
    }
    // As the store's reader does: the sections its journal record holds, from a prefix.
    let want = teigeodata_format::component::Components::of(&kept).into();
    assert_eq!(
        Engine::installed_sections(&bytes[..64], len, want),
        Ok(None)
    );
    let ranges = Engine::installed_sections(head, len, want)
        .unwrap()
        .unwrap();
    let read: Vec<(u64, Box<[u8]>)> = ranges
        .iter()
        .map(|&(o, l)| (o, bytes[o as usize..(o + l) as usize].into()))
        .collect();
    assert_eq!(read.len(), sections.len());
    let installed = Engine::new();
    installed
        .open_installed(head, len, read, want, &OpenOptions::default())
        .unwrap();
    assert_eq!(
        strings(&installed.search(&name, 5).unwrap(), "id"),
        strings(&whole.search(&name, 5).unwrap(), "id")
    );
    sections[0].0 += 1;
    let e = Engine::new()
        .open_sections(head, len, sections, &options)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Corrupt);
}

#[test]
fn get_returns_one_row_with_every_column() {
    let (engine, model) = open();
    let row = country(&model);
    let id = model.ids[row].to_string();
    let blob = engine.get(&id).unwrap();
    let r = Reader::new(blob.as_bytes()).unwrap();
    assert_eq!(r.rows(), 1);
    assert_eq!(
        r.names().collect::<Vec<_>>(),
        [
            "id",
            "name",
            "kind",
            "level",
            "lat",
            "lon",
            "elevation",
            "parent",
            "tz",
            "iso",
            "population",
            "population_kind",
            "class",
            "former"
        ]
    );
    assert_eq!(strings(&blob, "id"), [Some(id)]);
    assert_eq!(strings(&blob, "name"), [Some("Synthland".to_owned())]);
    assert_eq!(strings(&blob, "kind"), [Some("country".to_owned())]);
    let lat = f64s(&blob, "lat")[0];
    assert!((lat - model.points[row].lat_degrees()).abs() < 1e-9);
    // An unknown but well-formed ID: no row. A malformed one: an argument error.
    assert_eq!(rows(&engine.get("tgd:np/zzzzzz").unwrap()), 0);
    let e = engine.get("not an id").unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument);
}

#[test]
fn search_reverse_and_admin_answer_as_blobs() {
    let (engine, model) = open();
    let hits = engine.search("Synthland", 5).unwrap();
    assert_eq!(strings(&hits, "name")[0].as_deref(), Some("Synthland"));
    let r = Reader::new(hits.as_bytes()).unwrap();
    assert!(matches!(r.column("score"), Some(View::I32(_))));
    // An empty search still carries its score column.
    let none = engine.search("qqqqqqqq", 5).unwrap();
    let r = Reader::new(none.as_bytes()).unwrap();
    assert_eq!(r.rows(), 0);
    assert!(r.column("score").is_some());

    let p = model.points[model.points.len() - 1];
    let (lat, lon) = (p.lat_degrees(), p.lon_degrees());
    let near = engine.reverse(lat, lon, 3).unwrap();
    let meters = f64s(&near, "meters");
    assert_eq!(meters.len(), 3);
    assert!(meters.windows(2).all(|w| w[0] <= w[1]), "{meters:?}");
    assert_eq!(f64s(&near, "bearing").len(), 3);

    let units = engine.admin_at(lat, lon).unwrap();
    let kinds = strings(&units, "kind");
    assert_ne!(kinds.len(), 0);
    assert!(
        kinds.iter().all(|k| k.as_deref() != Some("settlement")),
        "{kinds:?}"
    );
}

/// A label (D-406): the settlement or unit first with its role, then the named units holding
/// the point, coarse to fine, as `context`; the country is always among them.
#[test]
fn a_label_answers_with_its_role_and_context() {
    let (engine, model) = open();
    for p in model.points.iter().step_by(37) {
        let (lat, lon) = (p.lat_degrees(), p.lon_degrees());
        let blob = engine.label_at(lat, lon).unwrap();
        let role = strings(&blob, "role");
        assert!(
            matches!(role[0].as_deref(), Some("settlement" | "unit")),
            "{role:?}"
        );
        assert!(role[1..].iter().all(|r| r.as_deref() == Some("context")));
        let kinds = strings(&blob, "kind");
        if role[0].as_deref() == Some("settlement") {
            assert_eq!(kinds[1].as_deref(), Some("country"), "{kinds:?}");
        }
        assert!(kinds.contains(&Some("country".to_owned())), "{kinds:?}");
        assert_eq!(f64s(&blob, "meters").len(), role.len());
    }
    assert_eq!(
        engine.label_at(91.0, 0.0).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

/// Places of one name get the ancestor that tells them apart; a unique name gets none.
#[test]
fn distinguish_qualifies_only_shared_names() {
    let (engine, model) = open();
    let ids: Vec<String> = model.ids.iter().map(ToString::to_string).collect();
    let blob = engine.distinguish(&ids.join(",")).unwrap();
    let (names, quals) = (strings(&blob, "name"), strings(&blob, "qualifier"));
    assert_eq!(names.len(), ids.len());
    let mut qualified = 0;
    for (i, (n, q)) in names.iter().zip(&quals).enumerate() {
        let shared = names.iter().enumerate().any(|(j, m)| j != i && m == n);
        assert_eq!(q.is_some(), shared, "{n:?} {q:?}");
        qualified += usize::from(q.is_some());
    }
    assert!(qualified > 10, "{qualified}");
    assert_eq!(rows(&engine.distinguish("").unwrap()), 0);
    assert_eq!(
        engine.distinguish("x,y").unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

/// `names` lists every name, canonical first, with its tag, type, origin and machine flag;
/// `name_in` picks a person's name in the language before a machine's, and the language and
/// script must both match when the script is given (TG-37).
#[test]
fn names_and_the_name_in_a_language() {
    use teigeodata_engine::{NameType, Origin, Tag};
    let mut model = synthetic(400, 11);
    let row = country(&model);
    let name = |text: &str, script: &str, kind, origin: Origin| common::OwnedName {
        text: text.into(),
        lang: Tag::new("ne"),
        script: Tag::new(script),
        kind: Some(kind),
        valid: (None, None),
        rule: origin.code(),
    };
    model.names[row].extend([
        name("Sinthalyanda", "Latn", NameType::Alt, Origin::Romanisation),
        name("सिन्थल्याण्ड", "Deva", NameType::Official, Origin::Official),
        name("सिन्थल्याण्ड गणराज्य", "Deva", NameType::Alt, Origin::Official),
    ]);
    let engine = Engine::new();
    engine.open_bytes(&model.encode()).unwrap();
    let id = model.ids[row].to_string();

    let all = engine.names(&id).unwrap();
    assert_eq!(strings(&all, "name")[0].as_deref(), Some("Synthland"));
    assert_eq!(rows(&all), 4);
    let lang = strings(&all, "lang");
    assert_eq!(lang[0], None);
    assert_eq!(lang[2].as_deref(), Some("ne-Deva"));
    assert_eq!(strings(&all, "kind")[2].as_deref(), Some("official"));
    let r = Reader::new(all.as_bytes()).unwrap();
    let Some(View::U8(machine)) = r.column("machine") else {
        panic!("machine is not u8")
    };
    assert_eq!(machine.u8s().collect::<Vec<_>>(), [0, 1, 0, 0]);

    // A person's name before the romanisation stored ahead of it; the first in stored order.
    let ne = engine.name_in(&id, "ne").unwrap();
    assert_eq!(strings(&ne, "name"), [Some("सिन्थल्याण्ड".to_owned())]);
    let latn = engine.name_in(&id, "ne-Latn").unwrap();
    assert_eq!(strings(&latn, "name"), [Some("Sinthalyanda".to_owned())]);
    assert_eq!(rows(&engine.name_in(&id, "hi").unwrap()), 0);
    assert_eq!(rows(&engine.name_in(&id, "not a tag").unwrap()), 0);
    assert_eq!(rows(&engine.names("tgd:np/zzzzzz").unwrap()), 0);
    assert_eq!(
        engine.names("nope").unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

/// A former unit (`FLAG_FORMER`) reads 1 in `former`; a current one 0 (TG-22).
#[test]
fn a_former_unit_says_so() {
    let mut model = synthetic(400, 11);
    let row = (0..model.ids.len())
        .find(|&r| model.kinds[r] == teigeodata_core::PlaceKind::Admin)
        .unwrap();
    model.flags[row] = teigeodata_format::places::FLAG_FORMER;
    let engine = Engine::new();
    engine.open_bytes(&model.encode()).unwrap();
    let former = |r: usize| {
        let blob = engine.get(&model.ids[r].to_string()).unwrap();
        let r = Reader::new(blob.as_bytes()).unwrap();
        let Some(View::U8(v)) = r.column("former") else {
            panic!("former is not u8")
        };
        v.u8s().collect::<Vec<_>>()
    };
    assert_eq!(former(row), [1]);
    assert_eq!(former(country(&model)), [0]);
}

#[test]
fn errors_are_typed() {
    let (engine, _) = open();
    let code = |r: teigeodata_api::Result<Blob>| r.unwrap_err().code;
    assert_eq!(
        code(engine.search("x", LIMIT_MAX + 1)),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        code(engine.reverse(91.0, 0.0, 1)),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        code(engine.reverse(f64::NAN, 0.0, 1)),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        code(engine.admin_at(0.0, 181.0)),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        engine.open_bytes(b"not a pack").unwrap_err().code,
        ErrorCode::Corrupt
    );
    let missing = engine.open_file("/nonexistent/teigeodata.tgd").unwrap_err();
    assert_eq!(missing.code, ErrorCode::Io);
    assert_eq!(engine.layers(), 1, "a failed open adds nothing");
}

/// Queries from four threads while the main thread adds packs: each answer is whole, from one
/// snapshot (D-141), and no call blocks another.
#[test]
fn many_threads_query_while_packs_are_added() {
    let (engine, model) = open();
    let engine = Arc::new(engine);
    let id = model.ids[country(&model)].to_string();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let (engine, id) = (Arc::clone(&engine), id.clone());
            std::thread::spawn(move || {
                for _ in 0..100 {
                    let blob = engine.get(&id).unwrap();
                    assert_eq!(strings(&blob, "name"), [Some("Synthland".to_owned())]);
                    assert!(rows(&engine.search("Synthland", 3).unwrap()) >= 1);
                }
            })
        })
        .collect();
    for seed in 0..4 {
        let other = synthetic(50, 100 + seed);
        engine.open_bytes(&other.encode()).unwrap();
    }
    for w in workers {
        w.join().unwrap();
    }
    assert_eq!(engine.layers(), 5);
}

#[test]
fn the_handle_is_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Engine>();
}

/// `bindings/fixtures/synth.tgd`, the pack every language's parity test opens, is the
/// synthetic model's, byte for byte; `TEIGEODATA_WRITE_FIXTURE=1` rewrites it.
#[test]
fn the_bindings_fixture_is_current() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../bindings/fixtures/synth.tgd"
    );
    let bytes = fixture().encode();
    if std::env::var_os("TEIGEODATA_WRITE_FIXTURE").is_some() {
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, &bytes).unwrap();
    }
    let on_disk = std::fs::read(path).unwrap();
    assert!(
        on_disk == bytes,
        "{path} is stale: rerun with TEIGEODATA_WRITE_FIXTURE=1"
    );
}

/// `bindings/fixtures/outline.tgd`, the outlined pack every language's `boundary` parity check
/// opens, is the synthetic country with its outline and hole, byte for byte;
/// `TEIGEODATA_WRITE_FIXTURE=1` rewrites it.
#[test]
fn the_outline_fixture_is_current() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../bindings/fixtures/outline.tgd"
    );
    let bytes = common::outlined(true).0.encode();
    if std::env::var_os("TEIGEODATA_WRITE_FIXTURE").is_some() {
        std::fs::write(path, &bytes).unwrap();
    }
    let on_disk = std::fs::read(path).unwrap_or_default();
    assert!(
        on_disk == bytes,
        "{path} is stale: rerun with TEIGEODATA_WRITE_FIXTURE=1"
    );
}

/// `bindings/fixtures/dem.tgd`: one DEM tile (64 × 64 samples of 1″, Copernicus GLO-30) at
/// tile row 3,496 and column 14,400 (27.83° to 27.85° N, 76.00° to 76.02° E), sloping east.
fn dem_fixture() -> Vec<u8> {
    use teigeodata_format::dem::{self, DATUM_EGM2008, Family, Grid, GridInput, THRESHOLDS};
    use teigeodata_format::{Encoding, Kind, Writer};
    let family = Family::standard();
    let q: Vec<i32> = (0..4096).map(|i| 500 + (i % 64) / 8).collect();
    let tile = dem::encode_tile(&q, 6, &family, &THRESHOLDS, &dem::TileOptions::default()).unwrap();
    let grid = Grid {
        tile_row0: 3_496,
        tile_col0: 14_400,
        tile_rows: 1,
        tile_cols: 1,
        lat_step: 10,
        lon_step: 10,
        step_mm: 2_000,
        datum: DATUM_EGM2008,
        source: dem::Source::CopernicusGlo30.code(),
        tile_log2: 6,
        first_tile: 0,
    };
    let tiles = [Some(tile.as_slice())];
    let body = dem::encode(
        &[GridInput {
            grid,
            tiles: &tiles,
        }],
        &family,
        &THRESHOLDS,
    )
    .unwrap();
    Writer::new("zz", "places", "2026.11.0")
        .unwrap()
        .pack(&[(Kind::DEM, Encoding::TABLE, 1, &body)], None)
        .unwrap()
}

#[test]
fn the_dem_fixture_is_current_and_answers_heights() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../bindings/fixtures/dem.tgd"
    );
    let bytes = dem_fixture();
    if std::env::var_os("TEIGEODATA_WRITE_FIXTURE").is_some() {
        std::fs::write(path, &bytes).unwrap();
    }
    assert!(std::fs::read(path).unwrap() == bytes, "{path} is stale");
    let engine = Engine::new();
    engine.open_bytes(&bytes).unwrap();
    let h = engine.elevation_at(27.84, 76.01).unwrap();
    let r = Reader::new(h.as_bytes()).unwrap();
    assert_eq!(
        r.names().collect::<Vec<_>>(),
        ["meters", "source", "resolution_m", "datum"]
    );
    let m = f64s(&h, "meters")[0];
    assert!((1_000.0..1_020.0).contains(&m), "{m}");
    assert_eq!(strings(&h, "source"), [Some("copernicus-glo30".to_owned())]);
    assert_eq!(strings(&h, "datum"), [Some("EGM2008".to_owned())]);
    assert!((f64s(&h, "resolution_m")[0] - 30.9).abs() < 0.1);
    // Off the grid: no row, every column still there.
    let none = engine.elevation_at(27.5, 85.5).unwrap();
    assert_eq!(rows(&none), 0);
    assert_eq!(Reader::new(none.as_bytes()).unwrap().names().count(), 4);
    let e = engine.elevation_at(95.0, 0.0).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument);
}

/// `bindings/fixtures/tz.tgd`: zone rules only, tzdb `2026f`: Kathmandu as tzdb has it (LMT,
/// +0530 from 1920, +0545 from 1986) and New York from its footer (US rules since 2007).
fn tz_fixture() -> Vec<u8> {
    use teigeodata_format::tz_rules::{self, TypeRow, ZoneInput, ZoneRules};
    use teigeodata_format::{Encoding, Kind, Tag, Writer};
    let t = |offset, is_dst, abbr: &str| TypeRow {
        offset,
        is_dst,
        abbr: abbr.into(),
    };
    let kathmandu = ZoneRules {
        version: 2,
        transitions: vec![(-1_577_923_200, 1), (504_901_800, 2)],
        types: vec![
            t(20_476, false, "LMT"),
            t(19_800, false, "+0530"),
            t(20_700, false, "+0545"),
        ],
        footer: tz_rules::parse_footer("<+0545>-5:45").unwrap(),
        first_abbr: 0,
    };
    let new_york = ZoneRules {
        version: 2,
        transitions: Vec::new(),
        types: vec![t(-18_000, false, "EST")],
        footer: tz_rules::parse_footer("EST5EDT,M3.2.0,M11.1.0").unwrap(),
        first_abbr: 0,
    };
    let zones = [
        ZoneInput {
            name: "America/New_York",
            rules: &new_york,
            place: None,
        },
        ZoneInput {
            name: "Asia/Kathmandu",
            rules: &kathmandu,
            place: None,
        },
    ];
    let body = tz_rules::encode(&zones, false).unwrap();
    let mut w = Writer::new("tz", "places", "2026.11.0").unwrap();
    w.manifest(Tag::TZDB, b"2026f").unwrap();
    w.pack(&[(Kind::TZ_RULES, Encoding::TABLE, 2, &body)], None)
        .unwrap()
}

fn i64s(blob: &Blob, name: &str) -> Vec<i64> {
    let r = Reader::new(blob.as_bytes()).unwrap();
    match r.column(name) {
        Some(View::I32(v)) => v.i32s().map(i64::from).collect(),
        Some(View::I64(v)) => v.i64s().collect(),
        Some(View::U8(v)) => v.u8s().map(i64::from).collect(),
        _ => panic!("{name} is not an integer column"),
    }
}

/// The zone rules through the handle: offsets at an instant, a civil time's offsets (unique,
/// a gap, an overlap), the zones, where rules start and the tzdb release; an unknown zone
/// has no row and a bad date is the caller's error.
#[test]
fn the_tz_fixture_is_current_and_answers_zone_rules() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../bindings/fixtures/tz.tgd"
    );
    let bytes = tz_fixture();
    if std::env::var_os("TEIGEODATA_WRITE_FIXTURE").is_some() {
        std::fs::write(path, &bytes).unwrap();
    }
    assert!(std::fs::read(path).unwrap() == bytes, "{path} is stale");
    let engine = Engine::new();
    assert_eq!(engine.tz_version(), "");
    engine.open_bytes(&bytes).unwrap();
    assert_eq!(engine.tz_version(), "2026f");
    assert_eq!(
        strings(&engine.tz_zones().unwrap(), "zone"),
        [
            Some("America/New_York".to_owned()),
            Some("Asia/Kathmandu".to_owned())
        ]
    );

    let at = |zone, unix| {
        let o = engine.tz_offset_at(zone, unix).unwrap();
        (i64s(&o, "seconds"), i64s(&o, "dst"), strings(&o, "abbr"))
    };
    let one = |abbr: &str| vec![Some(abbr.to_owned())];
    assert_eq!(
        at("Asia/Kathmandu", 0),
        (vec![19_800], vec![0], one("+0530"))
    );
    assert_eq!(
        at("Asia/Kathmandu", 1_700_000_000),
        (vec![20_700], vec![0], one("+0545"))
    );
    // 2024-07-01 12:00 UTC: summer time in New York.
    assert_eq!(
        at("America/New_York", 1_719_835_200),
        (vec![-14_400], vec![1], one("EDT"))
    );
    assert_eq!(at("Europe/Nowhere", 0), (vec![], vec![], vec![]));
    assert_eq!(
        engine
            .tz_offset_at("Asia/Kathmandu", i64::MAX)
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );

    let local = |zone, y, mo, d, h, mi| {
        let l = engine.tz_local(zone, y, mo, d, h, mi, 0).unwrap();
        (strings(&l, "kind"), i64s(&l, "before"), i64s(&l, "after"))
    };
    let kind = |k: &str| vec![Some(k.to_owned())];
    assert_eq!(
        local("Asia/Kathmandu", 2026, 1, 1, 9, 0),
        (kind("unique"), vec![20_700], vec![20_700])
    );
    assert_eq!(
        local("America/New_York", 2024, 3, 10, 2, 30),
        (kind("gap"), vec![-18_000], vec![-14_400])
    );
    assert_eq!(
        local("America/New_York", 2024, 11, 3, 1, 30),
        (kind("overlap"), vec![-14_400], vec![-18_000])
    );
    assert_eq!(
        local("Europe/Nowhere", 2024, 1, 1, 0, 0),
        (vec![], vec![], vec![])
    );
    for (mo, d, h) in [(13, 1, 0), (2, 30, 0), (1, 1, 24), (0, 1, 0)] {
        let e = engine
            .tz_local("Asia/Kathmandu", 2024, mo, d, h, 0, 0)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidArgument, "{mo}-{d} {h}h");
    }

    let start = |zone| i64s(&engine.tz_rules_start(zone).unwrap(), "unix");
    assert_eq!(start("Asia/Kathmandu"), [-1_577_923_200]);
    assert_eq!(
        start("America/New_York"),
        [teigeodata_format::tz_rules::MIN_UNIX]
    );
    assert_eq!(start("Europe/Nowhere"), Vec::<i64>::new());
}

/// The `tz` section of `bindings/parity.json` holds what Rust answers on `tz.tgd`.
#[test]
fn the_tz_parity_matches_rust() {
    let parity: serde_json::Value =
        serde_json::from_str(include_str!("../../../bindings/parity.json")).unwrap();
    let p = &parity["tz"];
    let s = |v: &serde_json::Value| v.as_str().unwrap().to_owned();
    let n = |v: &serde_json::Value| v.as_i64().unwrap();
    let engine = Engine::new();
    engine
        .open_bytes(
            &std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../bindings/fixtures/tz.tgd"
            ))
            .unwrap(),
        )
        .unwrap();
    assert_eq!(p["fixture"], "fixtures/tz.tgd");
    assert_eq!(engine.tz_version(), s(&p["version"]));
    let zones: Vec<Option<String>> = p["zones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|z| Some(s(z)))
        .collect();
    assert_eq!(strings(&engine.tz_zones().unwrap(), "zone"), zones);
    let o = &p["offset"];
    let got = engine.tz_offset_at(&s(&o["zone"]), n(&o["unix"])).unwrap();
    assert_eq!(i64s(&got, "seconds"), [n(&o["seconds"])]);
    assert_eq!(i64s(&got, "dst"), [n(&o["dst"])]);
    assert_eq!(strings(&got, "abbr"), [Some(s(&o["abbr"]))]);
    for kind in ["gap", "overlap"] {
        let c = &p[kind];
        let v: Vec<i64> = c["civil"].as_array().unwrap().iter().map(n).collect();
        let u = |i: usize| u32::try_from(v[i]).unwrap();
        let got = engine
            .tz_local(
                &s(&c["zone"]),
                i32::try_from(v[0]).unwrap(),
                u(1),
                u(2),
                u(3),
                u(4),
                u(5),
            )
            .unwrap();
        assert_eq!(strings(&got, "kind"), [Some(kind.to_owned())]);
        assert_eq!(i64s(&got, "before"), [n(&c["before"])]);
        assert_eq!(i64s(&got, "after"), [n(&c["after"])]);
    }
    let st = &p["start"];
    assert_eq!(
        i64s(&engine.tz_rules_start(&s(&st["zone"])).unwrap(), "unix"),
        [n(&st["unix"])]
    );
    assert_eq!(rows(&engine.tz_offset_at(&s(&p["unknown"]), 0).unwrap()), 0);
}

/// The engine section of `bindings/parity.json`, which every language checks, holds what Rust
/// answers on the fixture.
#[test]
fn the_parity_file_matches_rust() {
    let parity: serde_json::Value =
        serde_json::from_str(include_str!("../../../bindings/parity.json")).unwrap();
    let p = &parity["engine"];
    let s = |v: &serde_json::Value| v.as_str().unwrap().to_owned();
    let n = |v: &serde_json::Value| v.as_f64().unwrap();
    let ids = |v: &serde_json::Value| -> Vec<Option<String>> {
        v.as_array().unwrap().iter().map(|x| Some(s(x))).collect()
    };
    let engine = Engine::new();
    let path = format!(
        "{}/../../bindings/{}",
        env!("CARGO_MANIFEST_DIR"),
        s(&p["fixture"])
    );
    assert_eq!(engine.open_file(&path), Ok(0));

    let g = &p["get"];
    let blob = engine.get(&s(&g["id"])).unwrap();
    let r = Reader::new(blob.as_bytes()).unwrap();
    assert_eq!(
        serde_json::json!(r.names().collect::<Vec<_>>()),
        p["columns"]
    );
    assert_eq!(strings(&blob, "name"), [Some(s(&g["name"]))]);
    assert_eq!(strings(&blob, "kind"), [Some(s(&g["kind"]))]);
    assert_eq!(f64s(&blob, "lat"), [n(&g["lat"])]);
    assert_eq!(f64s(&blob, "lon"), [n(&g["lon"])]);
    let Some(View::U32(people)) = r.column("population") else {
        panic!("population")
    };
    assert_eq!(people.u32s().collect::<Vec<_>>(), [COUNTRY_PEOPLE]);
    assert_eq!(f64::from(COUNTRY_PEOPLE), n(&g["population"]));
    assert_eq!(
        strings(&blob, "population_kind"),
        [Some(s(&g["population_kind"]))]
    );

    let q = &p["search"];
    let hits = engine
        .search(&s(&q["query"]), q["limit"].as_u64().unwrap() as u32)
        .unwrap();
    assert_eq!(strings(&hits, "id")[0], Some(s(&q["first_id"])));

    let w = &p["search_with"];
    let options = SearchOptions {
        focus_lat: Some(n(&w["focus_lat"])),
        focus_lon: Some(n(&w["focus_lon"])),
        focus_scale_m: Some(n(&w["focus_scale_m"])),
        strict: false,
    };
    let limit = w["limit"].as_u64().unwrap() as u32;
    let got = engine
        .search_with(&s(&w["query"]), limit, &options)
        .unwrap();
    assert_eq!(strings(&got, "id"), ids(&w["ids"]));
    let plain = engine.search(&s(&w["query"]), limit).unwrap();
    assert_ne!(
        strings(&plain, "id"),
        ids(&w["ids"]),
        "the focus must matter"
    );

    // Open options: a flipped section byte, found at open by eager verification only.
    let o = &p["open_with"];
    let good = std::fs::read(&path).unwrap();
    let at = {
        let pack = teigeodata_format::Pack::open(&good).unwrap();
        let section = pack.section(teigeodata_format::Kind::ELEVATION).unwrap();
        section.bytes().as_ptr() as usize - good.as_ptr() as usize + section.bytes().len() / 2
    };
    assert_eq!(o["corrupt_at"].as_u64(), Some(at as u64), "corrupt_at");
    let mut bad = good;
    bad[at] ^= 0xff;
    let eager = OpenOptions {
        verify: Verify::Eager,
        ..OpenOptions::default()
    };
    let scratch = Engine::new();
    assert_eq!(
        scratch.open_bytes_with(&bad, &eager).unwrap_err().code,
        ErrorCode::Corrupt
    );
    assert_eq!(scratch.open_bytes(&bad), Ok(0));
    let deep = OpenOptions {
        outline_level: Some(u32::try_from(o["bad_outline_level"].as_u64().unwrap()).unwrap()),
        ..OpenOptions::default()
    };
    assert_eq!(
        scratch.open_file_with(&path, &deep).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    let points = Engine::new();
    let only = OpenOptions {
        components: s(&o["components"]),
        languages: s(&o["languages"]),
        ..OpenOptions::default()
    };
    points.open_file_with(&path, &only).unwrap();
    assert_eq!(rows(&points.get(&s(&g["id"])).unwrap()), 1);
    assert_eq!(
        points.search("Synthland", 1).unwrap_err().code,
        ErrorCode::MissingComponent
    );
    let odd = OpenOptions {
        components: s(&o["bad_components"]),
        ..OpenOptions::default()
    };
    assert_eq!(
        points.open_file_with(&path, &odd).unwrap_err().code,
        ErrorCode::InvalidArgument
    );

    let v = &p["reverse"];
    let near = engine
        .reverse(
            n(&v["lat"]),
            n(&v["lon"]),
            v["limit"].as_u64().unwrap() as u32,
        )
        .unwrap();
    assert_eq!(strings(&near, "id"), ids(&v["ids"]));
    assert!((f64s(&near, "meters")[0] - n(&v["first_meters"])).abs() < 0.1);

    let a = &p["admin_at"];
    let units = engine.admin_at(n(&a["lat"]), n(&a["lon"])).unwrap();
    assert_eq!(strings(&units, "id"), ids(&a["ids"]));

    for (method, call) in [
        (
            "parent",
            Engine::parent as fn(&Engine, &str) -> teigeodata_api::Result<Blob>,
        ),
        ("ancestors", Engine::ancestors),
        ("children", Engine::children),
    ] {
        let c = &p[method];
        let got = call(&engine, &s(&c["id"])).unwrap();
        assert_eq!(strings(&got, "id"), ids(&c["ids"]), "{method}");
    }
    let c = &p["nearby"];
    let got = engine
        .nearby(&s(&c["id"]), c["limit"].as_u64().unwrap() as u32)
        .unwrap();
    assert_eq!(strings(&got, "id"), ids(&c["ids"]));
    let c = &p["within_radius"];
    let got = engine
        .within_radius(
            n(&c["lat"]),
            n(&c["lon"]),
            n(&c["meters"]),
            c["limit"].as_u64().unwrap() as u32,
        )
        .unwrap();
    assert_eq!(strings(&got, "id"), ids(&c["ids"]));
    let c = &p["tz_at"];
    let got = engine.tz_at(n(&c["lat"]), n(&c["lon"])).unwrap();
    assert_eq!(strings(&got, "tz"), [Some(s(&c["tz"]))]);
    let c = &p["by_iso"];
    let got = engine.by_iso(&s(&c["code"])).unwrap();
    assert_eq!(strings(&got, "id"), [Some(s(&c["id"]))]);
    assert_eq!(strings(&got, "iso"), [Some(s(&c["code"]).to_uppercase())]);
    let e = engine.by_iso(&s(&p["bad_iso"])).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument);

    let c = &p["elevation_at"];
    let dem = format!(
        "{}/../../bindings/{}",
        env!("CARGO_MANIFEST_DIR"),
        s(&c["fixture"])
    );
    assert_eq!(engine.open_file(&dem), Ok(1));
    let got = engine.elevation_at(n(&c["lat"]), n(&c["lon"])).unwrap();
    assert!((f64s(&got, "meters")[0] - n(&c["meters"])).abs() < 1e-6);
    assert_eq!(strings(&got, "source"), [Some(s(&c["source"]))]);

    let c = &p["postal_lookup"];
    let got = engine
        .postal_lookup(&s(&c["code"]), &s(&c["scheme"]))
        .unwrap();
    assert_eq!(strings(&got, "postal"), ids(&c["postal"]));
    assert_eq!(strings(&got, "id"), ids(&c["ids"]));
    let c = &p["postal_prefix"];
    let got = engine
        .postal_prefix(
            &s(&c["input"]),
            &s(&c["scheme"]),
            c["limit"].as_u64().unwrap() as u32,
        )
        .unwrap();
    assert_eq!(strings(&got, "postal"), ids(&c["postal"]));
    let c = &p["postal_at"];
    let got = engine.postal_at(n(&c["lat"]), n(&c["lon"])).unwrap();
    assert_eq!(strings(&got, "postal"), ids(&c["postal"]));
    assert_eq!(strings(&got, "code_kind"), ids(&c["code_kind"]));
    let c = &p["postal_codes_of"];
    let got = engine.postal_codes_of(&s(&c["id"])).unwrap();
    assert_eq!(strings(&got, "postal"), ids(&c["postal"]));

    let c = &p["distance"];
    let got = engine.distance(&s(&c["from"]), &s(&c["to"])).unwrap();
    assert!((f64s(&got, "meters")[0] - n(&c["meters"])).abs() < 1e-6);
    assert!((f64s(&got, "bearing")[0] - n(&c["bearing"])).abs() < 1e-6);
    assert_eq!(
        rows(&engine.distance(&s(&c["from"]), "tgd:np/1").unwrap()),
        0
    );

    let c = &p["boundary"];
    let outlined = Engine::new();
    outlined
        .open_file(&format!(
            "{}/../../bindings/{}",
            env!("CARGO_MANIFEST_DIR"),
            s(&c["fixture"])
        ))
        .unwrap();
    let lod = c["lod"].as_u64().unwrap() as u32;
    let got = outlined.boundary(&s(&c["id"]), lod).unwrap();
    let r = Reader::new(got.as_bytes()).unwrap();
    assert_eq!(
        serde_json::json!(r.names().collect::<Vec<_>>()),
        c["columns"]
    );
    assert_eq!(strings(&got, "id"), [Some(s(&c["id"]))]);
    assert_eq!(strings(&got, "geojson"), [Some(s(&c["geojson"]))]);
    assert_eq!(f64s(&got, "tolerance_m"), [n(&c["tolerance_m"])]);
    let Some(View::U64(v)) = r.column("vertices") else {
        panic!("vertices")
    };
    assert_eq!(v.u64s().next(), c["vertices"].as_u64());
    let Some(View::U32(l)) = r.column("lod") else {
        panic!("lod")
    };
    assert_eq!(l.u32s().next(), Some(lod));
    assert_eq!(
        rows(&outlined.boundary(&s(&c["unknown_id"]), 0).unwrap()),
        0
    );
    let bad = c["bad_lod"].as_u64().unwrap() as u32;
    assert_eq!(
        outlined.boundary(&s(&c["id"]), bad).unwrap_err().code,
        ErrorCode::InvalidArgument
    );

    let e = engine.get(&s(&p["bad_id"])).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument);
    for (name, code) in [("Io", ErrorCode::Io), ("Corrupt", ErrorCode::Corrupt)] {
        assert_eq!(parity["error_codes"][name], code as i32);
    }
}

#[test]
fn the_place_graph_radius_zone_and_codes() {
    let (engine, model) = open();
    let country = model.ids[country(&model)].to_string();
    let children = strings(&engine.children(&country).unwrap(), "id");
    assert_eq!(children.len(), 8, "{children:?}");
    // Every child's parent is the country, and its ancestors end there.
    for child in children.iter().flatten() {
        assert_eq!(
            strings(&engine.parent(child).unwrap(), "id"),
            [Some(country.clone())]
        );
        let up = strings(&engine.ancestors(child).unwrap(), "id");
        assert_eq!(up.last(), Some(&Some(country.clone())));
    }
    assert_eq!(
        rows(&engine.parent(&country).unwrap()),
        0,
        "a root has no parent"
    );
    assert_eq!(rows(&engine.ancestors("tgd:np/zzzzzz").unwrap()), 0);
    assert_eq!(rows(&engine.children("tgd:np/zzzzzz").unwrap()), 0);

    // nearby never answers the place itself; within_radius is reverse with a cap.
    let some = model.ids[model.ids.len() - 1].to_string();
    let near = strings(&engine.nearby(&some, 5).unwrap(), "id");
    assert_eq!(near.len(), 5);
    assert!(!near.contains(&Some(some.clone())));
    let p = model.points[model.points.len() - 1];
    let (lat, lon) = (p.lat_degrees(), p.lon_degrees());
    let all = f64s(&engine.reverse(lat, lon, 50).unwrap(), "meters");
    let cap = all[10];
    let within = f64s(&engine.within_radius(lat, lon, cap, 50).unwrap(), "meters");
    assert!(
        within.len() >= 11 && within.iter().all(|m| *m <= cap),
        "{within:?}"
    );
    assert_eq!(rows(&engine.within_radius(lat, lon, 0.0, 5).unwrap()), 1);
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        let e = engine.within_radius(lat, lon, bad, 5).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidArgument, "{bad}");
    }

    let zone = engine.tz_at(lat, lon).unwrap();
    assert_eq!(rows(&zone), 1);
    assert!(strings(&zone, "tz")[0].is_some());
    assert_eq!(rows(&engine.by_iso("FR").unwrap()), 0);
}

#[test]
fn postal_codes_answer_with_their_places() {
    let engine = Engine::new();
    engine.open_bytes(&fixture().encode()).unwrap();
    let hit = engine.postal_lookup("106 01", "").unwrap();
    let r = Reader::new(hit.as_bytes()).unwrap();
    let names: Vec<_> = r.names().collect();
    assert_eq!(
        names[names.len() - 5..],
        ["postal", "scheme", "code_kind", "valid_from", "valid_to"]
    );
    assert_eq!(strings(&hit, "postal"), [Some("10601".to_owned())]);
    assert_eq!(strings(&hit, "scheme"), [Some("np".to_owned())]);
    let nulls = r.nulls("valid_to").unwrap();
    assert!(nulls.is_null(0), "no end date");
    // Another scheme, an unknown code, an empty prefix: no rows.
    assert_eq!(rows(&engine.postal_lookup("10601", "gb").unwrap()), 0);
    assert_eq!(rows(&engine.postal_lookup("99999", "").unwrap()), 0);
    assert_eq!(rows(&engine.postal_prefix("", "", 5).unwrap()), 0);
    assert_eq!(rows(&engine.postal_prefix("1060", "", 4).unwrap()), 4);
    assert_eq!(
        engine
            .postal_prefix("1", "", LIMIT_MAX + 1)
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    // A pack without postal codes answers none, not an error.
    let (plain, _) = open();
    assert_eq!(rows(&plain.postal_lookup("10601", "").unwrap()), 0);
    assert_eq!(rows(&plain.postal_at(27.5, 85.5).unwrap()), 0);
}

#[test]
fn packs_are_removed_by_their_layer_id() {
    let (engine, model) = open();
    let id = model.ids[country(&model)].to_string();
    let other = engine.open_bytes(&synthetic(50, 3).encode()).unwrap();
    assert_eq!((other, engine.layers()), (1, 2));
    // A held snapshot keeps answering while its pack goes.
    let blob = engine.get(&id).unwrap();
    assert!(engine.remove(0));
    assert!(!engine.remove(0), "already gone");
    assert!(!engine.remove(7), "never added");
    assert_eq!(engine.layers(), 1);
    assert_eq!(strings(&blob, "name"), [Some("Synthland".to_owned())]);
    // IDs are not reused.
    assert_eq!(engine.open_bytes(&model.encode()), Ok(2));
    assert!(engine.remove(other) && engine.remove(2));
    assert_eq!(engine.layers(), 0);
    assert_eq!(rows(&engine.get(&id).unwrap()), 0);
}

#[test]
fn a_focus_ranks_the_nearest_of_same_named_places_first() {
    let (engine, model) = open();
    // A name several places share: the focus at each of them puts that one first.
    let mut rows_of = std::collections::BTreeMap::<&str, Vec<usize>>::new();
    for (row, names) in model.names.iter().enumerate() {
        if let Some(n) = names.first() {
            rows_of.entry(n.text.as_str()).or_default().push(row);
        }
    }
    let (shared, rows_named) = rows_of.into_iter().find(|(_, r)| r.len() > 1).unwrap();
    let shared = shared.to_owned();
    let same: Vec<String> = rows_named
        .iter()
        .map(|&r| model.ids[r].to_string())
        .collect();
    let rank = |b: &Blob, id: &str| {
        strings(b, "id")
            .iter()
            .position(|x| x.as_deref() == Some(id))
    };
    let base = engine.search(&shared, 50).unwrap();
    let mut lifted = 0;
    for id in &same {
        let row = model.ids.iter().position(|p| p.to_string() == *id).unwrap();
        let options = SearchOptions {
            focus_lat: Some(model.points[row].lat_degrees()),
            focus_lon: Some(model.points[row].lon_degrees()),
            focus_scale_m: Some(1_000.0),
            strict: false,
        };
        let got = engine.search_with(&shared, 50, &options).unwrap();
        let (before, after) = (rank(&base, id).unwrap(), rank(&got, id).unwrap());
        assert!(
            after <= before,
            "{shared}: {id} fell from {before} to {after}"
        );
        lifted += usize::from(after < before);
    }
    assert!(lifted > 0, "a focus lifted none of {same:?}");
    let strict = SearchOptions {
        strict: true,
        ..SearchOptions::default()
    };
    assert!(rows(&engine.search_with(&shared, 5, &strict).unwrap()) >= 2);
    let bad = |o: SearchOptions| engine.search_with("x", 1, &o).unwrap_err().code;
    let half = SearchOptions {
        focus_lat: Some(1.0),
        ..SearchOptions::default()
    };
    assert_eq!(bad(half), ErrorCode::InvalidArgument);
    let zero = SearchOptions {
        focus_scale_m: Some(0.0),
        ..SearchOptions {
            focus_lon: Some(1.0),
            ..half
        }
    };
    assert_eq!(bad(zero), ErrorCode::InvalidArgument);
    let off = SearchOptions {
        focus_lat: Some(91.0),
        ..SearchOptions {
            focus_lon: Some(1.0),
            ..half
        }
    };
    assert_eq!(bad(off), ErrorCode::InvalidArgument);
}

#[test]
fn open_options_choose_verification_and_outline_levels() {
    let model = synthetic(60, 5);
    let good = model.encode();
    // One flipped byte inside the elevation section: found at open only when verifying
    // eagerly; a lazy open checks it the first time a query reads it.
    let at = {
        let pack = teigeodata_format::Pack::open(&good).unwrap();
        let section = pack.section(teigeodata_format::Kind::ELEVATION).unwrap();
        section.bytes().as_ptr() as usize - good.as_ptr() as usize + section.bytes().len() / 2
    };
    let mut bad = good.clone();
    bad[at] ^= 0xff;
    let engine = Engine::new();
    let eager = OpenOptions {
        verify: Verify::Eager,
        ..OpenOptions::default()
    };
    assert_eq!(
        engine.open_bytes_with(&bad, &eager).unwrap_err().code,
        ErrorCode::Corrupt
    );
    assert_eq!(engine.open_bytes(&bad), Ok(0));
    assert_eq!(engine.open_bytes_with(&good, &eager), Ok(1));

    // A pack that does not split its outlines by level reads them all, whatever the level
    // (the engine's outline tests cover packs that do).
    let p = model.points[model.points.len() - 1];
    let (lat, lon) = (p.lat_degrees(), p.lon_degrees());
    let every = Engine::new();
    every.open_bytes(&good).unwrap();
    let top = Engine::new();
    let level0 = OpenOptions {
        outline_level: Some(0),
        outline_tolerance_m: 1000,
        load: Load::Read,
        ..OpenOptions::default()
    };
    top.open_bytes_with(&good, &level0).unwrap();
    assert_eq!(
        every.admin_at(lat, lon).unwrap().as_bytes(),
        top.admin_at(lat, lon).unwrap().as_bytes()
    );

    let deep = OpenOptions {
        outline_level: Some(256),
        ..OpenOptions::default()
    };
    assert_eq!(
        top.open_bytes_with(&good, &deep).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn open_options_name_components_and_languages() {
    let model = synthetic(60, 5);
    let bytes = model.encode();
    let only = |components: &str, languages: &str| OpenOptions {
        components: components.into(),
        languages: languages.into(),
        ..OpenOptions::default()
    };
    // Points only: a place is found by its ID, but search needs the names left out.
    let points = Engine::new();
    points.open_bytes_with(&bytes, &only("point", "")).unwrap();
    let id = model.ids[0].to_string();
    assert_eq!(rows(&points.get(&id).unwrap()), 1);
    assert_eq!(
        points.search("Synthland", 1).unwrap_err().code,
        ErrorCode::MissingComponent
    );
    // Names in two languages, spaces allowed around the commas.
    let named = Engine::new();
    named
        .open_bytes_with(&bytes, &only(" search , point ", "en, ne"))
        .unwrap();
    assert_eq!(
        strings(&named.search("Synthland", 1).unwrap(), "name")[0].as_deref(),
        Some("Synthland")
    );
    for (components, languages) in [
        ("pointy", ""),
        ("point,", ""),
        ("", "e"),
        ("", "en,ne,hi,mai,new,bho,ur,bn,ta"),
    ] {
        assert_eq!(
            named
                .open_bytes_with(&bytes, &only(components, languages))
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument,
            "{components:?} {languages:?}"
        );
    }
}

/// `bindings/fixtures/embedded.bin`: the tz fixture stored whole inside another file, at an
/// offset no page boundary has (4,099 filler bytes before it, 13 after), as an uncompressed
/// asset sits inside an Android APK.
fn embedded_fixture() -> Vec<u8> {
    let mut bytes = vec![0x5a_u8; 4099];
    bytes.extend_from_slice(&tz_fixture());
    bytes.extend_from_slice(&[0xa5; 13]);
    bytes
}

/// A pack inside another file opens from its range and answers; a range past the end is an
/// I/O error, a range one byte off is not a pack.
#[test]
fn the_embedded_fixture_is_current_and_opens_from_its_range() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../bindings/fixtures/embedded.bin"
    );
    let bytes = embedded_fixture();
    if std::env::var_os("TEIGEODATA_WRITE_FIXTURE").is_some() {
        std::fs::write(path, &bytes).unwrap();
    }
    assert!(std::fs::read(path).unwrap() == bytes, "{path} is stale");
    let length = u64::try_from(tz_fixture().len()).unwrap();
    let engine = Engine::new();
    assert_eq!(engine.open_file_range(path, 4099, length).unwrap(), 0);
    assert_eq!(engine.tz_version(), "2026f");
    let code = |r: teigeodata_api::Result<u32>| r.unwrap_err().code;
    assert_eq!(
        code(engine.open_file_range(path, 4099, length + 14)),
        ErrorCode::Io
    );
    assert_eq!(
        code(engine.open_file_range(path, 4098, length)),
        ErrorCode::Corrupt
    );
    // A range one byte long or short is not a pack either: the header names its own length.
    for len in [length - 1, length + 1] {
        assert_eq!(
            code(engine.open_file_range(path, 4099, len)),
            ErrorCode::Corrupt,
            "{len}"
        );
    }
    assert_eq!(engine.layers(), 1);
}
