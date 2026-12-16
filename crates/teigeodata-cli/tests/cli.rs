//! `tgd` end to end: the binary run on packs written here, its output read, its exit codes
//! checked (0 done, 1 refused, 2 usage).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::format_collect,
    reason = "tests: failures panic with their message; counts are small; short names for a path and a pack"
)]

#[path = "../../teigeodata-engine/tests/common/mod.rs"]
mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use teigeodata_format::{Encoding, Kind, Pack, Part, Tag, Writer, key_id, signer};

const ATTRIBUTION: &str = "© OpenStreetMap contributors, ODbL 1.0\nGeoNames, CC BY 4.0";

fn key() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[7; 32])
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A scratch directory for one test.
fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The model's pack again, with attribution and licence, signed by [`key`].
fn signed(model_pack: &[u8]) -> Vec<u8> {
    let p = Pack::open(model_pack).unwrap();
    let sections: Vec<(Kind, Encoding, u64, &[u8])> = p
        .sections()
        .filter(|s| s.kind() != Kind::BLOCK_HASHES)
        .map(|s| (s.kind(), s.encoding(), s.item_count(), s.bytes()))
        .collect();
    let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
    w.manifest(Tag::LICENCE, b"odbl").unwrap();
    w.manifest(Tag::ATTRIBUTION, ATTRIBUTION.as_bytes())
        .unwrap();
    if let Some(b) = p.manifest().get(Tag::BBOX) {
        w.manifest(Tag::BBOX, b).unwrap();
    }
    let key = key();
    w.pack(&sections, Some(&signer(&key))).unwrap()
}

/// A signed pack of `n` places in `d`.
fn pack_in(d: &Path, n: usize) -> PathBuf {
    let path = d.join("np.tgd");
    std::fs::write(&path, signed(&common::synthetic(n, 3).encode())).unwrap();
    path
}

fn tgd(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tgd"))
        .args(args)
        .output()
        .unwrap()
}

fn ok(args: &[&str]) -> String {
    let o = tgd(args);
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn json(args: &[&str]) -> Value {
    serde_json::from_str(&ok(args)).unwrap()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn inspect_shows_the_manifest_sections_and_components() {
    let d = dir("inspect");
    let p = pack_in(&d, 400);
    let j = json(&["inspect", s(&p), "--json"]);
    assert_eq!(j["manifest"]["address"], "np");
    assert_eq!(j["manifest"]["licence"], "odbl");
    assert_eq!(j["manifest"]["attribution"][1], "GeoNames, CC BY 4.0");
    assert_eq!(j["signed_by"], hex(&key_id(&key().verifying_key())));
    let sections = j["sections"].as_array().unwrap();
    assert!(
        sections
            .iter()
            .any(|x| x["kind"] == "PLACES" && x["component"] == "point")
    );
    let total: u64 = j["components"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_u64().unwrap())
        .sum();
    let listed: u64 = sections.iter().map(|x| x["bytes"].as_u64().unwrap()).sum();
    assert_eq!(total, listed, "every section's bytes are counted once");
    let text = ok(&["inspect", s(&p)]);
    assert!(text.starts_with("np places 2026.11.0"), "{text}");
    assert!(text.contains("attribution: 2 notices"), "{text}");
}

/// A kind split into parts (ADR-0040) is compared and listed part by part: a change in the
/// `ne` names alone shows as that part, the base part unchanged (it hid as "unchanged" when
/// only a kind's base part was compared).
#[test]
fn diff_and_inspect_show_each_part() {
    let d = dir("diff-parts");
    let model = common::synthetic(50, 3).encode();
    let base = Pack::open(&model).unwrap();
    let write = |name: &str, ne: &[u8]| {
        let mut sections: Vec<(Kind, Part, Encoding, u64, &[u8])> = base
            .sections()
            .filter(|s| s.kind() != Kind::BLOCK_HASHES)
            .map(|s| (s.kind(), s.part(), s.encoding(), s.item_count(), s.bytes()))
            .collect();
        sections.push((
            Kind::NAMES,
            Part::language("ne").unwrap(),
            Encoding::RAW,
            1,
            ne,
        ));
        let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
        w.manifest(Tag::LICENCE, b"odbl").unwrap();
        let path = d.join(name);
        std::fs::write(&path, w.pack_parts(&sections, None).unwrap()).unwrap();
        path
    };
    let (old, new) = (
        write("old.tgd", b"ne names"),
        write("new.tgd", b"ne names, changed"),
    );
    let j = json(&["diff", s(&old), s(&new), "--json"]);
    let change = |kind: &str| {
        j["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kind"] == kind)
            .map(|x| x["change"].clone())
    };
    assert_eq!(change("NAMES"), Some(Value::from("same")), "{j}");
    assert_eq!(change("NAMES `ne`"), Some(Value::from("changed")), "{j}");
    let text = ok(&["inspect", s(&new)]);
    assert!(text.contains("NAMES `ne`"), "{text}");
    let parts: Vec<Value> = json(&["inspect", s(&new), "--json"])["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["part"].clone())
        .collect();
    assert!(parts.contains(&Value::from("ne")) && parts.contains(&Value::from("base")));
}

#[test]
fn verify_checks_hashes_values_and_the_signature() {
    let d = dir("verify");
    let p = pack_in(&d, 400);
    let pk = hex(key().verifying_key().as_bytes());
    let out = ok(&["verify", s(&p), "--deep", "--key", &pk]);
    assert!(
        out.contains("checked value by value") && out.contains("signed by trusted key"),
        "{out}"
    );
    // Another key: refused.
    let other = hex(ed25519_dalek::SigningKey::from_bytes(&[8; 32])
        .verifying_key()
        .as_bytes());
    let o = tgd(&["verify", s(&p), "--key", &other]);
    assert_eq!(o.status.code(), Some(1));
    // A malformed key: refused before anything is read.
    assert_eq!(
        tgd(&["verify", s(&p), "--key", "abc"]).status.code(),
        Some(1)
    );
    // One flipped byte inside PLACES: named.
    let bytes = std::fs::read(&p).unwrap();
    let places = Pack::open(&bytes).unwrap().section(Kind::PLACES).unwrap();
    let at = places.bytes().as_ptr() as usize - bytes.as_ptr() as usize + 3;
    let mut bad = bytes.clone();
    bad[at] ^= 1;
    let q = d.join("bad.tgd");
    std::fs::write(&q, bad).unwrap();
    let o = tgd(&["verify", s(&q)]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("PLACES"),
        "{o:?}"
    );
    let j: Value = serde_json::from_slice(&tgd(&["verify", s(&q), "--json"]).stdout).unwrap();
    assert_eq!(j["ok"], false);
}

#[test]
fn diff_counts_each_change_by_id() {
    let d = dir("diff");
    let mut model = common::synthetic(500, 3);
    let old = d.join("old.tgd");
    std::fs::write(&old, signed(&model.encode())).unwrap();
    let same = json(&["diff", s(&old), s(&old), "--json"]);
    for what in ["added", "removed", "moved", "renamed", "retyped"] {
        assert_eq!(same["places"][what]["count"], 0, "{what}");
    }
    assert!(
        same["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["change"] == "same")
    );
    // Row 7 moves about 111 m north; rows 0..10 except the linked ones are dropped.
    let moved_id = model.ids[7];
    let p = model.points[7];
    model.points[7] =
        teigeodata_core::Point::from_degrees(p.lat_degrees() + 0.001, p.lon_degrees()).unwrap();
    let linked = model.linked_rows();
    let keep: Vec<u32> = (0..model.ids.len() as u32)
        .filter(|r| *r >= 10 || *r == 7 || linked.contains(r))
        .collect();
    let dropped = model.ids.len() - keep.len();
    let new_model = model.subset("np", &keep, |_| false);
    let new = d.join("new.tgd");
    std::fs::write(&new, signed(&new_model.encode())).unwrap();
    let j = json(&["diff", s(&old), s(&new), "--json", "--limit", "3"]);
    assert_eq!(j["places"]["removed"]["count"], dropped as u64);
    assert_eq!(j["places"]["added"]["count"], 0);
    assert_eq!(j["places"]["moved"]["count"], 1);
    assert_eq!(j["places"]["moved"]["first"][0]["id"], moved_id.to_string());
    let m = j["places"]["moved"]["first"][0]["meters"].as_f64().unwrap();
    assert!((m - 111.2).abs() < 1.0, "{m}");
    assert!(j["places"]["removed"]["first"].as_array().unwrap().len() <= 3);
    assert!(ok(&["diff", s(&old), s(&new)]).contains("moved: 1"));
    let back = json(&["diff", s(&new), s(&old), "--json"]);
    assert_eq!(back["places"]["added"]["count"], dropped as u64);
    assert_eq!(back["places"]["removed"]["count"], 0);
}

#[test]
fn extract_by_component_copies_the_closed_set_as_stored() {
    let d = dir("extract-components");
    let p = pack_in(&d, 600);
    let out = d.join("names.tgd");
    ok(&["extract", s(&p), "-o", s(&out), "--components", "search"]);
    let j = json(&["inspect", s(&out), "--json"]);
    let kinds: Vec<&str> = j["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["kind"].as_str().unwrap())
        .collect();
    for k in ["IDMAP", "PLACES", "NAMES", "SEARCH"] {
        assert!(kinds.contains(&k), "{k} missing: {kinds:?}");
    }
    for k in ["ELEVATION", "HIERARCHY", "PLACE_TZ"] {
        assert!(!kinds.contains(&k), "{k} kept: {kinds:?}");
    }
    assert_eq!(j["manifest"]["component"], "extract");
    assert_eq!(
        j["manifest"]["attribution"][0],
        "© OpenStreetMap contributors, ODbL 1.0"
    );
    assert_eq!(j["signed_by"], Value::Null);
    // Same bytes as the source's sections.
    let src = json(&["inspect", s(&p), "--json"]);
    let hash = |v: &Value, k: &str| {
        v["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kind"] == k)
            .unwrap()["hash"]
            .clone()
    };
    assert_eq!(hash(&j, "NAMES"), hash(&src, "NAMES"));
    ok(&["verify", s(&out), "--deep"]);
    // Asking for nothing, or for an unknown component, is refused.
    assert_eq!(
        tgd(&["extract", s(&p), "-o", s(&out)]).status.code(),
        Some(1)
    );
    assert_eq!(
        tgd(&["extract", s(&p), "-o", s(&out), "--components", "roads"])
            .status
            .code(),
        Some(2)
    );
}

/// A component extract of a pack with block hashes (a section of 1 MiB or more) and several
/// parts of one kind keeps every part and writes its own hashes. Before 2026-11-16 it copied
/// the source's `BLOCK_HASHES` and folded every part into the base one: "a section kind was given
/// twice", found extracting Nepal's lite pack without its terrain.
#[test]
fn extract_by_component_keeps_parts_and_rewrites_block_hashes() {
    let d = dir("extract-parts");
    let bytes = common::synthetic(600, 3).encode();
    let src = Pack::open(&bytes).unwrap();
    let names = src.section(Kind::NAMES).unwrap();
    let second = Part(1 << 16);
    let big = vec![7u8; (1 << 20) + 100];
    let mut sections: Vec<(Kind, Part, Encoding, u64, &[u8])> = src
        .sections()
        .filter(|s| s.kind() != Kind::BLOCK_HASHES)
        .map(|s| (s.kind(), s.part(), s.encoding(), s.item_count(), s.bytes()))
        .collect();
    sections.push((
        Kind::NAMES,
        second,
        names.encoding(),
        names.item_count(),
        names.bytes(),
    ));
    sections.push((Kind::DEM, Part::BASE, Encoding::RAW, 1, big.as_slice()));
    let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
    w.manifest(Tag::LICENCE, b"odbl").unwrap();
    let file = w.pack_parts(&sections, None).unwrap();
    let p = d.join("parts.tgd");
    std::fs::write(&p, &file).unwrap();
    let out = d.join("no-dem.tgd");
    ok(&["extract", s(&p), "-o", s(&out), "--components", "search"]);
    let kept = std::fs::read(&out).unwrap();
    let kept = Pack::open(&kept).unwrap();
    assert_eq!(
        kept.parts(Kind::NAMES).count(),
        2,
        "both parts of NAMES kept"
    );
    assert!(kept.part(Kind::NAMES, second).is_some());
    assert!(kept.section(Kind::DEM).is_none(), "terrain left out");
    ok(&["verify", s(&out)]);
    // With the terrain kept, the big section is covered by the extract's own block hashes.
    let all = d.join("all.tgd");
    ok(&[
        "extract",
        s(&p),
        "-o",
        s(&all),
        "--components",
        "search,dem",
    ]);
    let all = std::fs::read(&all).unwrap();
    let all = Pack::open(&all).unwrap();
    assert_eq!(all.parts(Kind::BLOCK_HASHES).count(), 1);
    assert_eq!(all.section(Kind::DEM).unwrap().bytes().len(), big.len());
}

#[test]
fn extract_by_box_keeps_the_places_in_it_with_their_chains() {
    let d = dir("extract-box");
    let p = pack_in(&d, 1_500);
    let full: Vec<Value> = ok(&["export", s(&p)])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    // The box around the middle of the places.
    let mut lats: Vec<f64> = full.iter().map(|r| r["lat"].as_f64().unwrap()).collect();
    let mut lons: Vec<f64> = full.iter().map(|r| r["lon"].as_f64().unwrap()).collect();
    lats.sort_by(f64::total_cmp);
    lons.sort_by(f64::total_cmp);
    let (s0, n0) = (lats[lats.len() / 4], lats[lats.len() * 3 / 4]);
    let (w0, e0) = (lons[lons.len() / 4], lons[lons.len() * 3 / 4]);
    let bbox = format!("{w0},{s0},{e0},{n0}");
    let out = d.join("box.tgd");
    ok(&["extract", s(&p), "-o", s(&out), "--bbox", &bbox]);
    ok(&["verify", s(&out), "--deep"]);
    let inside = |r: &Value| {
        let (la, lo) = (r["lat"].as_f64().unwrap(), r["lon"].as_f64().unwrap());
        (s0..=n0).contains(&la) && (w0..=e0).contains(&lo)
    };
    let kept: Vec<Value> = ok(&["export", s(&out)])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let want = full.iter().filter(|r| inside(r)).count();
    assert_eq!(
        kept.iter().filter(|r| inside(r)).count(),
        want,
        "every place in the box"
    );
    assert!(kept.len() < full.len());
    // A place outside the box is there only as an ancestor or a timezone area of one inside.
    let ids: std::collections::BTreeSet<&str> =
        kept.iter().map(|r| r["id"].as_str().unwrap()).collect();
    for r in &kept {
        if let Some(parent) = r["parent"].as_str() {
            assert!(ids.contains(parent), "{r}: its parent is not kept");
        }
        let same = full.iter().find(|f| f["id"] == r["id"]).unwrap();
        assert_eq!(r["parent"], same["parent"], "{r}: another parent");
        assert_eq!(r["name"], same["name"]);
        assert_eq!(r["timezone"], same["timezone"]);
    }
}

#[test]
fn export_streams_every_place_as_ndjson_or_geojson() {
    let d = dir("export");
    let p = pack_in(&d, 800);
    let rows = json(&["inspect", s(&p), "--json"])["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == "PLACES")
        .unwrap()["items"]
        .as_u64()
        .unwrap();
    let ndjson = ok(&["export", s(&p)]);
    assert_eq!(ndjson.lines().count() as u64, rows);
    let first: Value = serde_json::from_str(ndjson.lines().next().unwrap()).unwrap();
    for f in [
        "id",
        "name",
        "kind",
        "admin_level",
        "lat",
        "lon",
        "elevation",
        "parent",
        "timezone",
    ] {
        assert!(first.get(f).is_some(), "{f} missing in {first}");
    }
    let out = d.join("all.geojson");
    ok(&["export", s(&p), "--format", "geojson", "-o", s(&out)]);
    let g: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(g["type"], "FeatureCollection");
    assert_eq!(g["attribution"], ATTRIBUTION);
    let features = g["features"].as_array().unwrap();
    assert_eq!(features.len() as u64, rows);
    assert_eq!(features[0]["geometry"]["coordinates"][0], first["lon"]);
    assert_eq!(features[0]["properties"]["name"], first["name"]);
    assert!(features[0]["properties"].get("lat").is_none());
    // A reader that stops early ends the export quietly.
    let mut child = Command::new(env!("CARGO_BIN_EXE_tgd"))
        .args(["export", s(&p)])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0));
}

/// `export --names` gives each place's names with their languages, the very list
/// `get --names` gives (TG-23); without the flag the records carry none.
#[test]
fn export_names_gives_names_per_language_as_get_does() {
    let d = dir("export-names");
    let p = d.join("np.tgd");
    let mut m = common::synthetic(800, 3);
    let tag = teigeodata_format::names::Tag::new;
    for names in m.names.iter_mut().step_by(7) {
        names.push(common::OwnedName {
            text: "नाम".into(),
            lang: tag("ne"),
            script: tag("Deva"),
            kind: None,
            valid: (None, None),
            rule: 0,
        });
    }
    std::fs::write(&p, signed(&m.encode())).unwrap();
    assert!(records(&p).iter().all(|r| r.get("names").is_none()));
    let named: Vec<Value> = ok(&["export", s(&p), "--names"])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(
        named.iter().all(|r| r["names"].is_array()),
        "a record without names"
    );
    assert!(
        named
            .iter()
            .flat_map(|r| r["names"].as_array().unwrap())
            .any(|n| n["lang"] == "ne-Deva" && n["text"] == "नाम"),
        "no name carries its language"
    );
    let pack = ["--pack", s(&p)];
    for r in named.iter().step_by(97) {
        let got = one(&with(&["get", r["id"].as_str().unwrap(), "--names"], &pack));
        assert_eq!(&got[0], r);
    }
    let out = d.join("named.geojson");
    ok(&[
        "export",
        s(&p),
        "--format",
        "geojson",
        "--names",
        "-o",
        s(&out),
    ]);
    let g: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(g["features"][0]["properties"]["names"], named[0]["names"]);
}

#[test]
fn usage_and_missing_files_have_their_exit_codes() {
    assert_eq!(tgd(&["inspect"]).status.code(), Some(2));
    assert_eq!(tgd(&["nonsense"]).status.code(), Some(2));
    let o = tgd(&["inspect", "/no/such/pack.tgd"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("tgd: /no/such/pack.tgd"));
    assert!(ok(&["--help"]).contains("extract"));
}

#[test]
fn only_the_deep_check_finds_a_well_hashed_inconsistency() {
    let d = dir("verify-deep");
    let model = common::synthetic(300, 3);
    let bytes = model.encode();
    let p = Pack::open(&bytes).unwrap();
    // ELEVATION one row short: its hash is right, its row count is not.
    let short = vec![Some(9_i16); model.ids.len() - 1];
    let body = teigeodata_format::elevation::encode(&short)
        .unwrap()
        .unwrap();
    let sections: Vec<(Kind, Encoding, u64, &[u8])> = p
        .sections()
        .filter(|s| s.kind() != Kind::BLOCK_HASHES)
        .map(|s| {
            if s.kind() == Kind::ELEVATION {
                (s.kind(), s.encoding(), short.len() as u64, body.as_slice())
            } else {
                (s.kind(), s.encoding(), s.item_count(), s.bytes())
            }
        })
        .collect();
    let q = d.join("short.tgd");
    let w = Writer::new("np", "places", "2026.11.0").unwrap();
    std::fs::write(&q, w.pack(&sections, None).unwrap()).unwrap();
    ok(&["verify", s(&q)]);
    let o = tgd(&["verify", s(&q), "--deep"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("ELEVATION"),
        "{o:?}"
    );
}

#[test]
fn a_tiny_box_keeps_its_places_whole_chain() {
    let d = dir("extract-tiny");
    let p = pack_in(&d, 1_500);
    let full: Vec<Value> = ok(&["export", s(&p)])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let by_id = |id: &str| full.iter().find(|r| r["id"] == id).unwrap();
    // A place with a grandparent: its box holds it alone, its chain lies outside.
    let leaf = full
        .iter()
        .find(|r| {
            r["parent"]
                .as_str()
                .is_some_and(|p| by_id(p)["parent"].is_string())
        })
        .unwrap();
    let (la, lo) = (leaf["lat"].as_f64().unwrap(), leaf["lon"].as_f64().unwrap());
    let bbox = format!("{},{},{},{}", lo - 1e-6, la - 1e-6, lo + 1e-6, la + 1e-6);
    let out = d.join("tiny.tgd");
    ok(&["extract", s(&p), "-o", s(&out), "--bbox", &bbox]);
    let kept: Vec<Value> = ok(&["export", s(&out)])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mut at = leaf;
    while let Some(parent) = at["parent"].as_str() {
        let k = kept.iter().find(|r| r["id"] == at["id"]).unwrap();
        assert_eq!(k["parent"], parent, "{k}: the chain is cut");
        at = by_id(parent);
    }
}

/// A box extract keeps the terrain tiles that touch the box and drops the rest: before
/// 2026-11-16 it copied the whole grid, so the Kathmandu Valley out of Nepal's pack weighed
/// 70 MB, 68 MB of it terrain.
#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "tile numbers of a point on the globe"
)]
fn extract_by_box_crops_the_terrain() {
    let d = dir("extract-dem");
    let bytes = common::synthetic(600, 3).encode();
    let src = Pack::open(&bytes).unwrap();
    let full: Vec<Value> = {
        let p = d.join("places.tgd");
        std::fs::write(&p, &bytes).unwrap();
        ok(&["export", s(&p)])
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let (la, lo) = (
        full[0]["lat"].as_f64().unwrap(),
        full[0]["lon"].as_f64().unwrap(),
    );
    // 64″ tiles: the place's tile, with 40 more to the east of it.
    let row = ((90.0 - la) * 3600.0 / 64.0).floor() as u32;
    let col = ((lo + 180.0) * 3600.0 / 64.0).floor() as u32;
    let dem = plane_dem(row, col, 41);
    let mut sections: Vec<(Kind, Encoding, u64, &[u8])> = src
        .sections()
        .filter(|s| s.kind() != Kind::BLOCK_HASHES)
        .map(|s| (s.kind(), s.encoding(), s.item_count(), s.bytes()))
        .collect();
    sections.push((Kind::DEM, Encoding::TABLE, 41, &dem));
    let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
    w.manifest(Tag::LICENCE, b"odbl").unwrap();
    let p = d.join("terrain.tgd");
    std::fs::write(&p, w.pack(&sections, None).unwrap()).unwrap();
    // A box of a few metres around the place, in the west half of its tile.
    let out = d.join("box.tgd");
    let bbox = format!("{},{},{},{}", lo - 1e-5, la - 1e-5, lo + 1e-5, la + 1e-5);
    ok(&["extract", s(&p), "-o", s(&out), "--bbox", &bbox]);
    ok(&["verify", s(&out), "--deep"]);
    let kept = std::fs::read(&out).unwrap();
    let kept = Pack::open(&kept).unwrap();
    let section = kept.section(Kind::DEM).unwrap();
    assert!(
        section.item_count() <= 2,
        "{} tiles kept",
        section.item_count()
    );
    // The height at the place reads the same from both.
    let (lat, lon) = (format!("{la:.7}"), format!("{lo:.7}"));
    assert_eq!(
        ok(&["elevation", &lat, &lon, "--pack", s(&p)]),
        ok(&["elevation", &lat, &lon, "--pack", s(&out)])
    );
    // A tile 30 columns east is gone.
    let far = format!("{:.7}", -180.0 + (f64::from(col) + 30.5) * 64.0 / 3600.0);
    assert_eq!(
        tgd(&["elevation", &lat, &far, "--pack", s(&p)])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        tgd(&["elevation", &lat, &far, "--pack", s(&out)])
            .status
            .code(),
        Some(1)
    );
}

/// Every record `export` writes for the pack at `p`.
fn records(p: &Path) -> Vec<Value> {
    ok(&["export", s(p)])
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// `args`, then the packs, then `--json`.
fn with<'a>(args: &[&'a str], pack: &[&'a str]) -> Vec<&'a str> {
    [args, pack, &["--json"]].concat()
}

fn one(args: &[&str]) -> Vec<Value> {
    json(args).as_array().unwrap().clone()
}

#[test]
fn queries_answer_as_the_records_say() {
    let d = dir("queries");
    let p = pack_in(&d, 900);
    let all = records(&p);
    let settlement = all
        .iter()
        .filter(|r| r["kind"] == "settlement" && r["parent"].is_string())
        .nth(17)
        .unwrap();
    let id = settlement["id"].as_str().unwrap();
    let (lat, lon) = (
        settlement["lat"].as_f64().unwrap().to_string(),
        settlement["lon"].as_f64().unwrap().to_string(),
    );
    let pack = ["--pack", s(&p)];

    // get: the export's record, field for field (one mapping).
    for r in all.iter().step_by(97) {
        let got = one(&with(&["get", r["id"].as_str().unwrap()], &pack));
        assert_eq!(&got[0], r);
    }
    // reverse at its point: itself, 0 m away.
    let near = one(&with(&["reverse", &lat, &lon, "-k", "3"], &pack));
    assert_eq!(near[0]["id"], id);
    assert_eq!(near.len(), 3);
    assert_eq!(near[0]["meters"], 0.0);
    assert!(
        near.windows(2)
            .all(|w| w[0]["meters"].as_f64() <= w[1]["meters"].as_f64())
    );
    // near: never itself, nearest first, within the radius.
    let around = one(&with(&["near", id, "-k", "5"], &pack));
    assert_eq!(around.len(), 5);
    assert!(around.iter().all(|r| r["id"] != id));
    let r3 = around[2]["meters"].as_f64().unwrap();
    let radius = (r3 + 0.5).to_string();
    let inside = one(&with(&["near", id, "-k", "50", "--radius", &radius], &pack));
    assert!(
        inside.iter().all(|r| r["id"] != id),
        "itself within its radius"
    );
    assert!(
        inside.len() >= 3
            && inside
                .iter()
                .all(|r| r["meters"].as_f64().unwrap() <= r3 + 0.5)
    );
    // search: its name finds it; "name, parent" ranks it first.
    let name = settlement["name"].as_str().unwrap();
    let parent = all
        .iter()
        .find(|r| r["id"] == settlement["parent"])
        .unwrap();
    let q = format!("{name}, {}", parent["name"].as_str().unwrap());
    let hits = one(&with(&["search", &q, "-k", "5"], &pack));
    // Names repeat, so "name, parent" may boost several: it is among them, and every boosted
    // hit has that parent.
    let boosted: Vec<&Value> = hits
        .iter()
        .filter(|h| h["score"].as_i64().unwrap() > 1000)
        .collect();
    assert!(boosted.iter().any(|h| h["id"] == id), "{hits:?}");
    assert!(
        boosted.iter().all(|h| h["parent"] == settlement["parent"]),
        "{hits:?}"
    );
    // admin: coarse to fine, from the country.
    let units = one(&with(&["admin", &lat, &lon], &pack));
    assert_eq!(units[0]["kind"], "country");
    assert!(
        units
            .windows(2)
            .all(|w| w[0]["admin_level"].as_u64() < w[1]["admin_level"].as_u64())
    );
    // tz: of the place and at its point, the zone its record names.
    let of = one(&with(&["tz", id], &pack));
    let at = one(&with(&["tz", &lat, &lon], &pack));
    assert_eq!(of[0]["name"], settlement["timezone"]);
    assert_eq!(at[0]["name"], settlement["timezone"]);
}

#[test]
fn compatibility_outputs_come_from_the_native_record() {
    let d = dir("outputs");
    let p = pack_in(&d, 600);
    let all = records(&p);
    let r = all
        .iter()
        .find(|r| r["kind"] == "settlement" && r["parent"].is_string())
        .unwrap();
    let id = r["id"].as_str().unwrap();
    let n: Value = serde_json::from_str(&ok(&["get", id, "--pack", s(&p), "--nominatim"])).unwrap();
    let n = &n[0];
    assert_eq!(n["place_id"], id);
    assert_eq!(n["name"], r["name"]);
    assert_eq!(
        n["lat"].as_str().unwrap().parse::<f64>().unwrap(),
        r["lat"].as_f64().unwrap()
    );
    assert_eq!(n["boundingbox"][2], n["lon"]);
    let parent = all.iter().find(|x| x["id"] == r["parent"]).unwrap();
    let display = format!(
        "{}, {}",
        r["name"].as_str().unwrap(),
        parent["name"].as_str().unwrap()
    );
    assert!(
        n["display_name"].as_str().unwrap().starts_with(&display),
        "{n}"
    );
    assert_eq!(n["address"]["country_code"], "np");
    assert_eq!(n["licence"], ATTRIBUTION.replace('\n', "; "));
    for absent in ["osm_id", "osm_type", "class", "type", "importance"] {
        assert!(n.get(absent).is_none(), "{absent} is faked");
    }
    let g: Value = serde_json::from_str(&ok(&["get", id, "--pack", s(&p), "--geojson"])).unwrap();
    let mut props = g["features"][0]["properties"].clone();
    let mut native = r.clone();
    native
        .as_object_mut()
        .unwrap()
        .retain(|k, _| k != "lat" && k != "lon");
    props.as_object_mut().unwrap().retain(|_, _| true);
    assert_eq!(props, native);
    assert_eq!(g["features"][0]["geometry"]["coordinates"][1], r["lat"]);
    let text = ok(&["get", id, "--pack", s(&p)]);
    assert!(
        text.starts_with(r["name"].as_str().unwrap()) && text.contains(id),
        "{text}"
    );
    // Modes conflict; Nominatim is offered only where Nominatim has the query.
    assert_eq!(
        tgd(&["get", id, "--pack", s(&p), "--json", "--geojson"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        tgd(&["admin", "1", "2", "--pack", s(&p), "--nominatim"])
            .status
            .code(),
        Some(2)
    );
    // No result: the empty output, then exit 1; an unknown ID likewise.
    let o = tgd(&["tz", "-12.5", "-77", "--pack", s(&p), "--json"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&o.stdout).unwrap(),
        serde_json::json!([])
    );
    assert_eq!(
        tgd(&["get", "tgd:np/zzzzzz", "--pack", s(&p)])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        tgd(&["get", "nonsense", "--pack", s(&p)]).status.code(),
        Some(1)
    );
}

/// Every command has its help, and every shell's completion script names every command.
#[test]
fn every_command_has_help_and_completions() {
    let top = ok(&["--help"]);
    let commands: Vec<&str> = top
        .lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|c| *c != "help")
        .collect();
    assert!(commands.len() >= 23, "{commands:?}");
    for c in &commands {
        let h = ok(&[c, "--help"]);
        assert!(h.contains(&format!("Usage: tgd {c}")), "{c}: {h}");
    }
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let script = ok(&["completions", shell]);
        for c in &commands {
            assert!(script.contains(c), "{shell} completes {c}");
        }
    }
    assert_eq!(tgd(&["completions", "tcsh"]).status.code(), Some(2));
}

/// A DEM section of one row of `width` 64 × 64 tiles at 1″ from global tile (`row0`, `col0`),
/// each a plane 1,000 m high rising 2 m a column.
fn plane_dem(row0: u32, col0: u32, width: u32) -> Vec<u8> {
    use teigeodata_format::dem::{self, DATUM_EGM2008, Family, Grid, GridInput, THRESHOLDS};
    let q: Vec<i32> = (0..4096).map(|i| 500 + i % 64).collect();
    let family = Family::standard();
    let code = dem::encode_tile(&q, 6, &family, &THRESHOLDS, &dem::TileOptions::default()).unwrap();
    let grid = Grid {
        tile_row0: row0,
        tile_col0: col0,
        tile_rows: 1,
        tile_cols: width,
        lat_step: 10,
        lon_step: 10,
        step_mm: 2_000,
        datum: DATUM_EGM2008,
        source: dem::Source::CopernicusGlo30.code(),
        tile_log2: 6,
        first_tile: 0,
    };
    let tiles = vec![Some(code.as_slice()); width as usize];
    dem::encode(
        &[GridInput {
            grid,
            tiles: &tiles,
        }],
        &family,
        &THRESHOLDS,
    )
    .unwrap()
}

#[test]
fn elevation_reads_the_packs_terrain() {
    let d = dir("elevation");
    let body = plane_dem(3_496, 14_400, 1);
    let pack = d.join("dem.tgd");
    let bytes = Writer::new("np", "places", "2026.11.0")
        .unwrap()
        .pack(&[(Kind::DEM, Encoding::TABLE, 1, &body)], None)
        .unwrap();
    std::fs::write(&pack, bytes).unwrap();
    // Sample row 10, column 20 of the tile: 2 × (500 + 20) = 1,040 m.
    let lat = 90.0 - (3_496.0 * 64.0 + 10.0) / 3600.0;
    let lon = -180.0 + (14_400.0 * 64.0 + 20.0) / 3600.0;
    let (lat, lon) = (format!("{lat:.7}"), format!("{lon:.7}"));
    let text = ok(&["elevation", &lat, &lon, "--pack", s(&pack)]);
    assert_eq!(
        text.trim(),
        "1040.0 m above EGM2008 (Copernicus DEM GLO-30, 31 m spacing)"
    );
    let v = json(&["elevation", &lat, &lon, "--pack", s(&pack), "--json"]);
    assert_eq!(v["elevation_m"], 1040.0);
    assert_eq!(v["datum"], "EGM2008");
    assert_eq!(v["source"], "copernicus-glo30");
    assert_eq!(v["resolution_m"], 30.9);
    // No terrain there: exit 1, and null in JSON.
    let o = tgd(&["elevation", "10", "10", "--pack", s(&pack)]);
    assert_eq!(o.status.code(), Some(1));
    let o = tgd(&["elevation", "10", "10", "--pack", s(&pack), "--json"]);
    assert_eq!(o.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["elevation_m"].is_null());
}

/// ISO 3166 codes (D-197): the admin units at a point carry their codes in the native record
/// and the text line; Nominatim's `country_code` is the country's code.
#[test]
fn admin_units_show_their_iso_codes() {
    let d = dir("iso");
    let mut m = common::synthetic(300, 3);
    let mut n = 0;
    for (r, (&kind, &level)) in m.kinds.iter().zip(&m.levels).enumerate() {
        if kind == teigeodata_core::PlaceKind::Country {
            m.iso.push((r as u32, "NP".parse().unwrap()));
        } else if kind == teigeodata_core::PlaceKind::Admin && level == 1 {
            n += 1;
            m.iso.push((r as u32, format!("NP-D{n}").parse().unwrap()));
        }
    }
    let p = d.join("np.tgd");
    std::fs::write(&p, signed(&m.encode())).unwrap();
    let all = records(&p);
    let settlement = all
        .iter()
        .find(|r| r["kind"] == "settlement" && r["parent"].is_string())
        .unwrap();
    assert!(settlement.get("iso_code").is_none(), "only coded places");
    let (lat, lon) = (
        settlement["lat"].as_f64().unwrap().to_string(),
        settlement["lon"].as_f64().unwrap().to_string(),
    );
    let pack = ["--pack", s(&p)];
    let units = one(&with(&["admin", &lat, &lon], &pack));
    assert_eq!(units[0]["iso_code"], "NP");
    assert!(
        units[1]["iso_code"]
            .as_str()
            .is_some_and(|c| c.starts_with("NP-D")),
        "{units:?}"
    );
    let text = ok(&["admin", &lat, &lon, "--pack", s(&p)]);
    let first = text.lines().next().unwrap();
    assert!(first.contains("country NP "), "{text}");
    let id = settlement["id"].as_str().unwrap();
    let nominatim = json(&["get", id, "--pack", s(&p), "--nominatim"]);
    assert_eq!(nominatim[0]["address"]["country_code"], "np");
}

/// Postal codes (D-200): a code to its place in another script's digits, autocomplete, the
/// codes at a point through its district, JSON, and exit 1 for nothing found.
#[test]
fn postal_codes_answer_by_code_prefix_and_point() {
    use teigeodata_format::postal::{self, Code, CodeKind, Rule};
    let d = dir("postal");
    let mut m = common::synthetic(300, 3);
    let districts: Vec<u32> = m.admin.as_ref().unwrap().rows[1..].to_vec();
    let rules = [Rule {
        name: "np".into(),
        admin_aligned: true,
        ignore: " -".into(),
        templates: vec!["99999".into(), "9999999".into()],
        ..Rule::default()
    }];
    let mut codes = Vec::new();
    for (i, &row) in districts.iter().enumerate() {
        for (text, kind) in [
            (format!("1060{i}"), CodeKind::Area),
            (format!("1060{i}01"), CodeKind::Part),
        ] {
            codes.push(Code {
                scheme: "np".into(),
                code: text,
                place: row,
                kind,
                valid_from: None,
                valid_to: None,
                redirect: None,
            });
        }
    }
    let body = postal::encode(&rules, &codes, m.ids.len() as u32, true).unwrap();
    m.raw.push((Kind::POSTAL, codes.len() as u64, body));
    let p = d.join("np.tgd");
    std::fs::write(&p, signed(&m.encode())).unwrap();
    let pack = s(&p);
    let text = ok(&["postal", "१०६०२", "--pack", pack]);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.starts_with("np 10602\tarea\t"), "{text}");
    let v = json(&[
        "postal", "106", "--prefix", "--limit", "3", "--pack", pack, "--json",
    ]);
    let found: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["code"].as_str().unwrap())
        .collect();
    assert_eq!(found, ["10600", "1060001", "10601"]);
    // At district 2's centre: its code and its ward's.
    let all = records(&p);
    let id = v[0]["id"].as_str().unwrap();
    let d0 = all.iter().find(|r| r["id"] == id).unwrap();
    let (lat, lon) = (
        d0["lat"].as_f64().unwrap().to_string(),
        d0["lon"].as_f64().unwrap().to_string(),
    );
    let v = json(&["postal", &lat, &lon, "--pack", pack, "--json"]);
    let found: Vec<(&str, &str)> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["code"].as_str().unwrap(), c["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(found, [("10600", "area"), ("1060001", "part")]);
    assert_eq!(v[0]["id"], id);
    // Nothing found: exit 1; JSON still an empty array.
    let o = tgd(&["postal", "99999", "--pack", pack, "--json"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "[]");
}
