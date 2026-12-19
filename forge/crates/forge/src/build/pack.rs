//! Rows, IDs and sections of a built pack, then the read-back: every section is opened and
//! checked by the reader, and spot queries are compared with the input.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::ops::ControlFlow;
use std::path::Path;

use teigeodata_core::{E6, E7, IsoCode, Namespace, PlaceId, PlaceKind, Point, hilbert};
use teigeodata_format::components::{self, PopulationSource};
use teigeodata_format::elevation::Elevations as Heights;
use teigeodata_format::hierarchy::{self, Hierarchy};
use teigeodata_format::idmap::{self, IdMap};
use teigeodata_format::iso_codes::IsoCodes;
use teigeodata_format::names::{self, LanguageParts, NameRecord, NameSet, Names, TEXT_BUFFER};
use teigeodata_format::place_index::{self, Neighbour, PlaceIndex};
use teigeodata_format::places::{self, PlaceColumns, Places};
use teigeodata_format::postal::{self, Postal};
use teigeodata_format::redirects::{self, Fate, Redirects};
use teigeodata_format::region::{self, Options, Region};
use teigeodata_format::search::rules::{LEVEL_WORD, Rule};
use teigeodata_format::search::{self, EXACT, Maps, Search, SearchSet};
use teigeodata_format::{Bbox, Encoding, Kind, Pack, Part, SectionLabel, Tag, Writer};
use teigeodata_names::{SearchMap, fold, search_keys, substring_keys};

use super::ids::{Assignment, Registry, assign};
use super::{Args, Place, Profile, Zones, tags};

/// Whether a name can be stored: something is left after the search fold (not "?" or "-"),
/// and it is short enough that even escaped byte by byte (two codes per byte) it stays within
/// `names::MAX_CODES`.
pub(super) fn fits(text: &str) -> bool {
    text.len() <= names::MAX_CODES / 2 && !fold(text).is_empty()
}

/// Children per `PLACE_INDEX` box (D-082).
pub(super) const NODE: usize = 16;

pub(super) struct Input<'a> {
    pub(super) root: &'a Path,
    pub(super) args: &'a Args,
    /// The pack's address: the country code, or a split build's part (`np-p3`, D-191).
    pub(super) address: &'a str,
    /// A split build's part takes the country pack's IDs and redirects (D-191); the country
    /// pack allocates them through the registry.
    pub(super) given: Option<&'a Given>,
    pub(super) places: &'a [Place],
    pub(super) profile: &'a Profile,
    pub(super) zones: &'a Zones,
    /// (min lon, min lat, max lon, max lat).
    pub(super) coverage: (i32, i32, i32, i32),
    pub(super) file: &'a Path,
    /// The ID registry the build starts from, and where the updated one goes (none for a part).
    pub(super) registry: &'a Registry,
    pub(super) ids_file: Option<&'a Path>,
    /// The admin geometry of the `topology` stage, when the build adds it.
    pub(super) geometry: Option<&'a super::geometry::Geometry>,
    /// The postal codes, when the country has them and the build may read them.
    pub(super) postal: Option<&'a super::postal::Postal>,
    /// Place elevations, one per place in `places`, when the build samples a DEM.
    pub(super) elevation: Option<&'a super::elevation::Elevations>,
    /// The pack's area: its units' polygons, which its DEM section is masked to (D-192). Empty:
    /// no DEM section.
    pub(super) outline: &'a [&'a crate::geom::Polygon],
    /// The sources' notices, one per line (D-126).
    pub(super) attribution: &'a str,
    /// The timezone each source record states, by record key (D-138): the independent check
    /// of `PLACE_TZ`.
    pub(super) stated_tz: &'a BTreeMap<String, String>,
    /// The country's ISO 3166 codes (D-197), when it has `iso3166.yaml`.
    pub(super) iso: Option<&'a super::iso::Iso>,
    /// The timezones' compiled rules (D-196); a pack with timezone areas needs them.
    pub(super) tz_rules: Option<&'a super::tz_rules::Compiled>,
    /// The keys of the places whose population a grid modelled (D-123, D-351); every other
    /// population is a source's.
    pub(super) modelled_population: &'a BTreeSet<String>,
}

/// The search importance of a place (D-052, D-124, D-266), from what every source has: kind,
/// admin level and population, on one scale of 5 per tenfold population. A country (35) and a
/// first- or second-level unit (45) weigh their people as a city does (44, a capital 54), so a
/// city of a million comes near a region of a million and a region of 450 people does not
/// outrank it; a unit without a population counts as a typical one of its level
/// ([`UNKNOWN_POP`]). Below them the scale is D-124's, calibrated on Nepal's golden set: a
/// settlement 30, a local level 45, a lower unit 40, a locality 10. Measured 2026-11-14: the
/// world golden set 32 → 44 of 44, Nepal's recall@1 0.839 → 0.848 with no class worse, India's
/// 44 of 44.
///
/// A former unit (D-110) ranks below every current place: a search for a name means today's
/// place, and a former unit's population is that of a unit which no longer exists.
fn importance(p: &Place) -> u8 {
    if p.flags & places::FLAG_FORMER != 0 {
        return FORMER;
    }
    let base: u32 = match p.kind {
        PlaceKind::Country => 45,
        PlaceKind::Admin => match p.admin_level {
            1..=3 => 45,
            _ => 40,
        },
        PlaceKind::Settlement => {
            30 + u32::from(
                RANK_BONUS
                    .get(usize::from(rank_of(p)))
                    .copied()
                    .unwrap_or(0),
            )
        }
        PlaceKind::Locality => 10,
        _ => 1,
    };
    let unknown = match (p.kind, p.admin_level) {
        (PlaceKind::Admin, l @ 1..=2) => UNKNOWN_POP.get(usize::from(l - 1)).copied(),
        _ => None,
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "log10 of a population is below 11"
    )]
    let pop = p
        .population
        .filter(|&n| n > 0)
        .or(unknown)
        .map_or(0, |n| ((n as f64).log10() * 5.0) as u32);
    u8::try_from((base + pop).min(255)).unwrap_or(u8::MAX)
}

/// Lowers each unit named by number within its parent ([`NUMBERED`], [`is_numbered`]).
fn numbered_low(rows: &[&Place], importance: &mut [u8]) {
    let row_of: BTreeMap<&str, &Place> = rows.iter().map(|p| (p.key.as_str(), *p)).collect();
    for (p, i) in rows.iter().zip(importance.iter_mut()) {
        let parent = p.parent.as_deref().and_then(|k| row_of.get(k));
        if parent.is_some_and(|q| is_numbered(p, q)) {
            *i = (*i).min(NUMBERED);
        }
    }
}

/// Whether unit `p` is named by number within its unit `parent`: one of its names is one of the
/// parent's, `-` and digits of any script ("Kirtipur-3", "कीर्तिपुर-३").
fn is_numbered(p: &Place, parent: &Place) -> bool {
    p.kind == PlaceKind::Admin
        && parent.kind == PlaceKind::Admin
        && p.names.iter().any(|n| {
            parent.names.iter().any(|m| {
                n.text
                    .strip_prefix(m.text.as_str())
                    .and_then(|r| r.strip_prefix('-'))
                    .is_some_and(|d| !d.is_empty() && d.chars().all(char::is_numeric))
            })
        })
}

/// Whether `p` is a city whose name a unit holding it may share ([`below_their_city`]).
fn is_city(p: &Place) -> bool {
    p.kind == PlaceKind::Settlement && rank_of(p) >= CITY_RANK && p.flags & places::FLAG_FORMER == 0
}

/// A settlement's rank for ranking: its source's class, and a city at least when it has
/// [`CITY_POP`] people or more (D-266): `GeoNames` gives New York City and Lagos the plain class
/// of a populated place, so the seat rule and the city bonus missed them.
fn rank_of(p: &Place) -> u8 {
    if p.kind == PlaceKind::Settlement && p.population.is_some_and(|n| n >= CITY_POP) {
        p.rank.max(CITY_RANK)
    } else {
        p.rank
    }
}

/// The exact keys that name a place `of` picks, each with every row it names across the search
/// parts' maps: all that [`below_their_city`] and [`below_their_country`] read, without a union
/// of every key.
fn shared_keys<'m>(
    rows: &[&Place],
    maps: &'m [Maps],
    of: impl Fn(&Place) -> bool,
) -> BTreeMap<&'m str, BTreeSet<u32>> {
    let picked = |r: &u32| {
        usize::try_from(*r)
            .ok()
            .and_then(|r| rows.get(r))
            .is_some_and(|p| of(p))
    };
    let mut out: BTreeMap<&str, BTreeSet<u32>> = maps
        .iter()
        .flat_map(|m| &m.exact)
        .filter(|(_, set)| set.len() > 1 && set.iter().any(picked))
        .map(|(k, _)| (k.as_str(), BTreeSet::new()))
        .collect();
    for m in maps {
        for (k, set) in &mut out {
            if let Some(rows) = m.exact.get(*k) {
                set.extend(rows);
            }
        }
    }
    out
}

/// A first- or second-level unit ranks just below a city of its own name that it holds (D-158,
/// D-264): a search for "Tokyo", "Berlin" or "Seoul" means the city first, then the region,
/// and one for "Varanasi" or "Los Angeles" the city, then the district or county (the order of
/// the major geocoders); a region of more people than the city (both 5 per tenfold population,
/// a region 45, a city 44, D-266) would come first. Only a city counts, never a town: a town's rank often comes
/// from a stale seat code (Nepal's golden set wants district "Nuwakot", not the old seat of
/// that name). A lower unit is left alone: a municipality is often the city itself, its point
/// source a duplicate (Nepal's golden set wants the municipality for "Damak" and
/// "Kamalamai"). A city is a settlement of rank [`CITY_RANK`] or more; "its own name" is a
/// shared exact search key; "holds" is the parent chain.
fn below_their_city<'s>(
    rows: &[&Place],
    sets: impl Iterator<Item = &'s BTreeSet<u32>>,
    importance: &mut [u8],
) {
    let row_of: BTreeMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, p)| (p.key.as_str(), i))
        .collect();
    for set in sets.filter(|s| s.len() > 1) {
        for &s in set {
            let s = usize::try_from(s).unwrap_or(usize::MAX);
            let Some(city) = rows.get(s).filter(|p| is_city(p)) else {
                continue;
            };
            let below = importance.get(s).map_or(0, |i| i.saturating_sub(1));
            let mut up = city.parent.as_deref();
            // A parent chain is short; the bound only guards a cycle.
            for _ in 0..rows.len().min(64) {
                let Some(&a) = up.and_then(|k| row_of.get(k)) else {
                    break;
                };
                let unit = rows
                    .get(a)
                    .filter(|p| p.kind == PlaceKind::Admin && matches!(p.admin_level, 1 | 2));
                if unit.is_some()
                    && set.contains(&u32::try_from(a).unwrap_or(u32::MAX))
                    && let Some(i) = importance.get_mut(a)
                {
                    *i = (*i).min(below);
                }
                up = rows.get(a).and_then(|p| p.parent.as_deref());
            }
        }
    }
}

/// A place inside a country that shares the country's name ranks just below it (D-266): a
/// search for "Luxembourg", "Djibouti" or "Mexico" means the country first, then its capital
/// or region of that name (the order of the major geocoders); a small country's importance is
/// below its capital's. Runs after [`below_their_city`], so a country, then its city, then the
/// region. "Its name" is a shared exact search key; "inside" is the parent chain.
fn below_their_country<'s>(
    rows: &[&Place],
    sets: impl Iterator<Item = &'s BTreeSet<u32>>,
    importance: &mut [u8],
) {
    let row_of: BTreeMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, p)| (p.key.as_str(), i))
        .collect();
    let index = |r: u32| usize::try_from(r).unwrap_or(usize::MAX);
    for set in sets {
        for &c in set {
            let c = index(c);
            if rows.get(c).is_none_or(|p| p.kind != PlaceKind::Country) {
                continue;
            }
            let below = importance.get(c).map_or(0, |i| i.saturating_sub(1));
            for &o in set {
                let o = index(o);
                let mut up = rows.get(o).and_then(|p| p.parent.as_deref());
                // A parent chain is short; the bound only guards a cycle.
                for _ in 0..rows.len().min(64) {
                    let Some(&a) = up.and_then(|k| row_of.get(k)) else {
                        break;
                    };
                    if a == c {
                        if let Some(i) = importance.get_mut(o) {
                            *i = (*i).min(below);
                        }
                        break;
                    }
                    up = rows.get(a).and_then(|p| p.parent.as_deref());
                }
            }
        }
    }
}

/// The settlement rank of a city (`sources::settlement_rank`: 3 a city or first-level seat, 4
/// a national capital).
const CITY_RANK: u8 = 3;

/// A settlement of this many people ranks as a city at least ([`rank_of`], D-266): 1,000,000,
/// measured against 100,000, which failed Nepal's golden gate.
const CITY_POP: i64 = 1_000_000;

/// The population a first- and second-level unit without one counts as (D-266): a typical
/// region (1,000,000) and district (200,000), so a missing count neither lifts nor sinks it.
const UNKNOWN_POP: [i64; 2] = [1_000_000, 200_000];

/// A settlement's importance over the base 30 by its rank (`sources::settlement_rank`): none,
/// village, town, city, national capital (D-124). Calibrated on the golden set: a city's record
/// (44) beats the municipality of its name (40 + population); a town or village earns nothing,
/// since lifting them pushed prefix and ambiguous queries onto small places.
const RANK_BONUS: [u8; 5] = [0, 0, 0, 14, 24];

/// The importance of every former unit: below a settlement with no population, above a locality.
const FORMER: u8 = 25;

/// The importance of a unit named by number within its parent ("Kirtipur-3", a ward, D-363):
/// below a former unit, above a locality. Its name is its parent's plus a number, so a search
/// for the parent's name matches each of its numbered units too (a prefix, or a typo of one);
/// at a unit's weight they filled the list where a settlement of that name belonged. A query
/// with the number still finds the unit: only its exact key holds the number.
const NUMBERED: u8 = 20;

pub(super) fn e6(p: (i32, i32)) -> Result<Point<E6>, String> {
    Point::<E7>::from_units(p.1, p.0)
        .map(Point::to_e6)
        .ok_or_else(|| format!("point {p:?} is off the grid"))
}

/// The PLACES section of the rows.
pub(super) fn places_section(rows: &[&Place], points: &[Point<E6>]) -> Result<Vec<u8>, String> {
    let kinds: Vec<PlaceKind> = rows.iter().map(|p| p.kind).collect();
    let levels: Vec<u8> = rows.iter().map(|p| p.admin_level).collect();
    let flags: Vec<u32> = rows.iter().map(|p| p.flags).collect();
    let classes: Vec<u32> = rows.iter().map(|p| p.class).collect();
    let cols = PlaceColumns {
        points,
        kinds: &kinds,
        admin_levels: if levels.iter().any(|&l| l != 0) {
            &levels
        } else {
            &[]
        },
        classes: if classes.iter().any(|&c| c != 0) {
            &classes
        } else {
            &[]
        },
        flags: &flags,
    };
    places::encode(&cols).map_err(|e| e.to_string())
}

/// `PLACE_TZ` (D-134): each place's timezone area, the one the linked REGION `body` holds at
/// the place's stored point, so the area of a place and the area at its point agree.
fn place_tz_section(
    body: &[u8],
    zones: usize,
    points: &[Point<E6>],
) -> Result<Option<Body>, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let s = teigeodata_format::Section::unpacked(Kind::REGION, zones as u64, body);
    let r = Region::open(&s).map_err(e)?;
    Ok(teigeodata_format::place_tz::encode_from(&r, points)
        .map_err(e)?
        .map(|b| (Kind::PLACE_TZ, Encoding::TABLE, points.len() as u64, b)))
}

/// Coded rows and their codes, in row order.
type Coded = Vec<(u32, IsoCode)>;

/// Gate G-iso on the rows, the stale-key check on the country pack only, and the `ISO_CODES`
/// section of their codes added to `sections` (D-197): none without codes. Returns the codes.
fn iso_section(
    input: &Input<'_>,
    rows: &[&Place],
    sections: &mut Vec<Body>,
) -> Result<Coded, String> {
    let Some(iso) = input.iso else {
        return Ok(Vec::new());
    };
    let codes = super::iso::gate(iso, rows, input.given.is_none())?;
    let body = teigeodata_format::iso_codes::encode(&codes).map_err(|e| e.to_string())?;
    let k = codes.len() as u64;
    sections.extend(body.map(|b| (Kind::ISO_CODES, Encoding::TABLE, k, b)));
    Ok(codes)
}

/// The timezone sections, when the pack has zone areas: REGION linked to the areas' rows,
/// each place's zone (`PLACE_TZ`) and the zones' rules (`TZ_RULES`, D-196).
fn zone_sections(
    input: &Input<'_>,
    row_of: &BTreeMap<&str, u32>,
    points: &[Point<E6>],
    sections: &mut Vec<Body>,
) -> Result<(), String> {
    if input.zones.rings.is_empty() {
        return Ok(());
    }
    let body =
        region::encode(&input.zones.rings, &Options::default()).map_err(|e| e.to_string())?;
    let zone_rows: Vec<u32> = input
        .zones
        .places
        .iter()
        .map(|p| {
            row_of
                .get(p.key.as_str())
                .copied()
                .ok_or("a zone has no row")
        })
        .collect::<Result<_, _>>()?;
    let body = region::link(&body, &zone_rows).map_err(|e| e.to_string())?;
    if let Some(tz) = place_tz_section(&body, zone_rows.len(), points)? {
        sections.push(tz);
    }
    sections.push((Kind::REGION, Encoding::TABLE, zone_rows.len() as u64, body));
    sections.push(tz_rules_section(input, &zone_rows)?);
    Ok(())
}

/// `TZ_RULES` (D-196): the rules of each timezone area, linked to its PLACES row.
fn tz_rules_section(
    input: &Input<'_>,
    rows: &[u32],
) -> Result<(Kind, Encoding, u64, Vec<u8>), String> {
    let named: Vec<(&str, u32)> = input
        .zones
        .places
        .iter()
        .zip(rows)
        .map(|(p, &row)| {
            super::tz_rules::zone_name(&p.key)
                .map(|n| (n, row))
                .ok_or_else(|| format!("{}: not a zone key", p.key))
        })
        .collect::<Result<_, _>>()?;
    let compiled = input
        .tz_rules
        .ok_or("G-tzrules: a pack with timezone areas and no compiled rules")?;
    let body = super::tz_rules::section(compiled, &named)?;
    Ok((Kind::TZ_RULES, Encoding::TABLE, named.len() as u64, body))
}

/// The IDs a pack was written with, by place key, and its redirects: what a split build's
/// parts are given (D-191).
pub(super) struct Given {
    pub(super) ids: BTreeMap<String, PlaceId>,
    pub(super) moved: Vec<(PlaceId, Option<PlaceId>)>,
}

/// A written pack: its bytes, and the IDs it was written with.
pub(super) struct Built {
    pub(super) bytes: Vec<u8>,
    pub(super) given: Given,
}

pub(super) fn write(input: &Input<'_>) -> Result<(String, Built), String> {
    let places = input.places;
    // Rows: Hilbert order of the stored (1e-6°) point, ties by key.
    let mut order: Vec<(u64, &str, usize)> = Vec::with_capacity(places.len());
    for (i, p) in places.iter().enumerate() {
        order.push((hilbert(e6(p.point)?), p.key.as_str(), i));
    }
    order.sort_unstable();
    let rows: Vec<&Place> = order.iter().filter_map(|o| places.get(o.2)).collect();
    let row_of: BTreeMap<&str, u32> = rows
        .iter()
        .enumerate()
        .map(|(r, p)| (p.key.as_str(), u32::try_from(r).unwrap_or(u32::MAX)))
        .collect();
    if row_of.len() != rows.len() {
        return Err("two places share a key".into());
    }
    let n = rows.len();

    let points: Vec<Point<E6>> = rows.iter().map(|p| e6(p.point)).collect::<Result<_, _>>()?;
    let places_body = places_section(&rows, &points)?;
    // Heights in their own section (D-109, D-133), absent when no place has one.
    let (heights, sources) = super::elevation::in_rows(input.elevation, order.iter().map(|o| o.2));
    let heights_body =
        teigeodata_format::elevation::encode_with(&heights, &sources).map_err(|e| e.to_string())?;

    let parents: Vec<Option<u32>> = rows
        .iter()
        .map(|p| p.parent.as_deref().and_then(|k| row_of.get(k).copied()))
        .collect();
    let hierarchy_body = hierarchy::encode(&parents).map_err(|e| e.to_string())?;

    let (ids, moved, assigned) = ids_for(input, &rows)?;
    let idmap_body = idmap::encode(&ids).map_err(|e| e.to_string())?;

    // Names, search and substring by language (ADR-0040).
    let named = name_sections(&rows, input.profile, &input.args.admin, true)?;
    let substring = substring_sections(&named.names, &named.importance)?;
    let mut parts: Vec<PartBody> = Vec::new();
    for (kind, list) in [
        (Kind::NAMES, named.names),
        (Kind::SEARCH, named.search),
        (Kind::SUBSTRING, substring),
    ] {
        parts.extend(list.into_iter().map(|(p, b)| (kind, p, n as u64, b)));
    }
    let index_body = place_index::encode(&points, NODE).map_err(|e| e.to_string())?;

    let mut sections: Vec<Body> = vec![
        (Kind::IDMAP, Encoding::TABLE, n as u64, idmap_body),
        (Kind::PLACES, Encoding::TABLE, n as u64, places_body),
        (Kind::HIERARCHY, Encoding::TABLE, n as u64, hierarchy_body),
        (Kind::PLACE_INDEX, Encoding::TABLE, n as u64, index_body),
    ];
    let iso_codes = iso_section(input, &rows, &mut sections)?;
    terrain(input, heights_body, n, (&mut sections, &mut parts))?;
    let people = population_section(&rows, input.modelled_population, &mut sections)?;
    zone_sections(input, &row_of, &points, &mut sections)?;
    let mut lod_lines = Vec::new();
    if let Some(g) = input.geometry {
        sections.extend(super::geometry::sections(g, &rows, &row_of)?);
        parts.extend(super::geometry::outline_parts(g, &rows, &row_of)?);
        let (lod, lines) = super::geometry::lod_parts(&sections)?;
        parts.extend(lod);
        lod_lines = lines;
    }
    if let Some(p) = input.postal.filter(|p| !p.entries.is_empty()) {
        sections.push(postal_section(p, &row_of, n)?);
    }
    if !moved.is_empty() {
        let body = redirects::encode(&moved).map_err(|e| e.to_string())?;
        sections.push((Kind::REDIRECTS, Encoding::TABLE, moved.len() as u64, body));
    }

    let (bytes, key) = assemble(input, &sections, &parts, assigned.as_ref())?;
    // Read back from memory first: a pack that fails its checks is never written, and the
    // pack and its registry each replace the old file in one rename.
    let mut report = String::new();
    verify(
        &bytes,
        &rows,
        (&ids, &moved),
        input,
        key.as_ref(),
        &mut report,
    )?;
    verify_iso(&bytes, &iso_codes, &mut report)?;
    verify_populations(&bytes, &people, &mut report)?;
    crate::make::write_atomic(input.file, &bytes)?;
    if let (Some(assigned), Some(file)) = (&assigned, input.ids_file) {
        crate::make::write_atomic(file, assigned.registry.render().as_bytes())?;
        ids_report(assigned, file, input, &mut report);
    }
    if !lod_lines.is_empty() {
        let _ = writeln!(
            report,
            "\nOutline levels of detail (ADR-0040): {}.",
            lod_lines.join("; ")
        );
    }
    sections_table(&sections, &parts, &mut report);
    let _ = writeln!(
        report,
        "| **pack** | **{}** |\n\nBLAKE3 of the pack: `{}`.",
        bytes.len(),
        blake3::hash(&bytes).to_hex()
    );
    let given = Given {
        ids: rows.iter().map(|p| p.key.clone()).zip(ids).collect(),
        moved,
    };
    Ok((report, Built { bytes, given }))
}

/// The rows' IDs and the pack's redirects: given to a split build's part, else allocated
/// through the registry (whose outcome is returned).
#[allow(
    clippy::type_complexity,
    reason = "the IDs, the redirects and the registry outcome"
)]
fn ids_for(
    input: &Input<'_>,
    rows: &[&Place],
) -> Result<
    (
        Vec<PlaceId>,
        Vec<(PlaceId, Option<PlaceId>)>,
        Option<Assignment>,
    ),
    String,
> {
    if let Some(g) = input.given {
        let ids = rows
            .iter()
            .map(|p| {
                g.ids
                    .get(&p.key)
                    .copied()
                    .ok_or_else(|| format!("{}: no ID in the country pack", p.key))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((ids, g.moved.clone(), None))
    } else {
        let (ids, moved, assigned) = allocate(input, rows)?;
        Ok((ids, moved, Some(assigned)))
    }
}

/// The POSTAL section: every code links to its unit's row (D-105), with the place index.
fn postal_section(
    p: &super::postal::Postal,
    row_of: &BTreeMap<&str, u32>,
    n: usize,
) -> Result<Body, String> {
    let codes: Vec<postal::Code> = p
        .entries
        .iter()
        .map(|e| {
            let place = row_of.get(e.unit.as_str()).copied().ok_or_else(|| {
                format!("postal code {} names {}, which has no row", e.code, e.unit)
            })?;
            Ok(postal::Code {
                scheme: e.scheme.clone(),
                code: e.code.clone(),
                place,
                kind: e.kind,
                valid_from: None,
                valid_to: None,
                redirect: None,
            })
        })
        .collect::<Result<_, String>>()?;
    let places = u32::try_from(n).map_err(|_| "too many places")?;
    let body = postal::encode(&p.rules, &codes, places, true).map_err(|e| e.to_string())?;
    Ok((Kind::POSTAL, Encoding::TABLE, codes.len() as u64, body))
}

/// IDs: kept through the registry, new ones in row order (D-075, D-094); and this pack's
/// redirects.
#[allow(
    clippy::type_complexity,
    reason = "the IDs, the redirects and the registry outcome"
)]
fn allocate(
    input: &Input<'_>,
    rows: &[&Place],
) -> Result<(Vec<PlaceId>, Vec<(PlaceId, Option<PlaceId>)>, Assignment), String> {
    let cc: [u8; 2] = input
        .args
        .cc
        .as_bytes()
        .try_into()
        .map_err(|_| format!("{}: not a two-letter country code", input.args.cc))?;
    let ns = Namespace::from_country(cc).ok_or("not a country namespace")?;
    let keys: Vec<Vec<String>> = rows.iter().map(|p| p.sources.clone()).collect();
    let assigned = assign(input.registry, &keys, input.args.build_name())?;
    let id = |s: u64| PlaceId::new(ns, s).ok_or("serial out of range");
    let ids: Vec<PlaceId> = assigned
        .serials
        .iter()
        .map(|&s| id(s))
        .collect::<Result<_, _>>()?;
    let moved: Vec<(PlaceId, Option<PlaceId>)> = assigned
        .redirects
        .iter()
        .map(|&(s, t)| Ok((id(s)?, t.map(id).transpose()?)))
        .collect::<Result<_, &str>>()?;
    Ok((ids, moved, assigned))
}

pub(super) type Body = (Kind, Encoding, u64, Vec<u8>);

/// A section that is a part of its kind (ADR-0040): kind, part, item count, bytes.
pub(super) type PartBody = (Kind, Part, u64, Vec<u8>);

fn ids_report(a: &Assignment, ids_file: &Path, input: &Input<'_>, report: &mut String) {
    let _ = writeln!(
        report,
        "\nIDs ({}): {} kept, {} new, {} retired into a successor, {} retired with none; {} redirects in the pack. Registry: `{}`.",
        if input.registry.entries.is_empty() {
            "first build"
        } else {
            "from the registry"
        },
        a.kept,
        a.new,
        a.merged,
        a.gone,
        a.redirects.len(),
        ids_file
            .strip_prefix(input.root)
            .unwrap_or(ids_file)
            .display(),
    );
}

/// The summary's table of section sizes, parts listed after their base (ADR-0040).
fn sections_table(sections: &[Body], parts: &[PartBody], report: &mut String) {
    let _ = writeln!(report, "\n| Section | Bytes |\n|---|---:|");
    let mut listed: Vec<(Kind, Part, usize)> = sections
        .iter()
        .map(|s| (s.0, Part::BASE, s.3.len()))
        .chain(parts.iter().map(|s| (s.0, s.1, s.3.len())))
        .collect();
    listed.sort_unstable();
    for (kind, part, len) in listed {
        let _ = writeln!(report, "| {} | {len} |", SectionLabel(kind, part));
    }
}

/// The build ID: a hash of the forge version, the pinned sources, the command line and the IDs
/// the pack carries (the registry the build leaves; for a part of a split build, the one it was
/// given). Not the registry's path: a first build
/// (`--fresh-ids`) and its rebuild from the registry it wrote are the same build, so G-det
/// compares them byte for byte.
fn build_id(sources_lock: &[u8], args: &Args, registry: &str) -> u64 {
    let args = Args {
        ids: None,
        ..args.clone()
    };
    let mut h = blake3::Hasher::new();
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    h.update(sources_lock);
    h.update(format!("{args:?}").as_bytes());
    h.update(registry.as_bytes());
    let digest = h.finalize();
    u64::from_le_bytes(digest.as_bytes()[..8].try_into().unwrap_or([0; 8]))
}

/// The pack file: the manifest (coverage box, build ID, `SOURCE_DATE_EPOCH`), the sections,
/// and the signature when a key is given.
fn assemble(
    input: &Input<'_>,
    sections: &[Body],
    parts: &[PartBody],
    assigned: Option<&Assignment>,
) -> Result<(Vec<u8>, Option<ed25519_dalek::SigningKey>), String> {
    let mut w =
        Writer::new(input.address, "places", &input.args.release).map_err(|e| e.to_string())?;
    let (x0, y0, x1, y1) = input.coverage;
    let corner = |lat, lon| Point::<E7>::from_units(lat, lon).ok_or("coverage off the grid");
    let bbox = Bbox {
        min: corner(y0, x0)?,
        max: corner(y1, x1)?,
    };
    w.manifest(Tag::BBOX, &bbox.to_bytes())
        .map_err(|e| e.to_string())?;
    // ADR-0002: the main build is ODbL, the lite build CC BY 4.0.
    let licence = if input.args.lite { "cc-by-4.0" } else { "odbl" };
    w.manifest(Tag::LICENCE, licence.as_bytes())
        .map_err(|e| e.to_string())?;
    if let Some(r) = input.tz_rules.filter(|_| !input.zones.places.is_empty()) {
        w.manifest(Tag::TZDB, r.version.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    if !input.attribution.is_empty() {
        w.manifest(Tag::ATTRIBUTION, input.attribution.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let registry = assigned.map_or_else(|| input.registry.render(), |a| a.registry.render());
    let id = build_id(
        &fs::read(input.root.join("data/sources.lock")).map_err(|e| e.to_string())?,
        input.args,
        &registry,
    );
    let epoch = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    w.build_id(id).created_unix(epoch);
    let key = match &input.args.key {
        Some(path) => Some(signing_key(&input.root.join(path))?),
        None => None,
    };
    let signer = key.as_ref().map(teigeodata_format::signer);
    let bodies: Vec<(Kind, Part, Encoding, u64, &[u8])> = sections
        .iter()
        .map(|s| (s.0, Part::BASE, s.1, s.2, s.3.as_slice()))
        .chain(
            parts
                .iter()
                .map(|s| (s.0, s.1, Encoding::TABLE, s.2, s.3.as_slice())),
        )
        .collect();
    let bytes = w
        .pack_parts(
            &bodies,
            signer.as_ref().map(|s| s as &teigeodata_format::Sign<'_>),
        )
        .map_err(|e| e.to_string())?;
    drop(signer);
    Ok((bytes, key))
}

/// Adds the SEARCH keys of name `text` of row `row`: the one way every build keys a name
/// (packs, and a baseline slice rebuilding its keys from the names it keeps, D-152).
pub(super) fn add_keys(
    maps: &mut Maps,
    (text, origin): (&str, super::Origin),
    row: u32,
    profile: &Profile,
) {
    // A name added to fill a language gap (D-228: a transliteration or a donor label) is found
    // by its exact fold only, in a map of its own that a query scores below a name a person
    // wrote; no loose or phonetic key, so it never adds noise. A romanised display name is the
    // place's canonical name and keeps every key: it must be found as written.
    if matches!(
        origin,
        super::Origin::Transliteration | super::Origin::Donor
    ) {
        let k = fold(text);
        if !k.is_empty() && k.len() < 255 {
            maps.machine.entry(k).or_default().insert(row);
        }
        return;
    }
    search_keys(text, &profile.droppable, profile.phonetic, |m, k| {
        let map = match m {
            SearchMap::Exact => &mut maps.exact,
            SearchMap::Loose => &mut maps.loose,
            SearchMap::Phonetic => &mut maps.phonetic,
            // A map a later `teigeodata-names` adds has no section here yet.
            _ => return,
        };
        // Keys longer than the automaton allows are left out of search only.
        if k.len() < 255 {
            map.entry(k).or_default().insert(row);
        }
    });
}

/// The NAMES and SEARCH sections of a set of rows, each `(part, body)` in part order, the base
/// part first; and each row's search importance.
pub(super) struct NameParts {
    pub(super) names: Vec<(Part, Vec<u8>)>,
    pub(super) search: Vec<(Part, Vec<u8>)>,
    pub(super) importance: Vec<u8>,
}

/// The NAMES and SEARCH sections of the rows: one of each per language part when `split`
/// (ADR-0040, [`LanguageParts`]), else the base part alone. A name's search keys go to its
/// name's part; the base SEARCH part holds the importance, the query rules and the unit types,
/// which every part shares. One part's records are in memory at a time; the search maps of all
/// parts together hold what one unsplit map did.
pub(super) fn name_sections(
    rows: &[&Place],
    profile: &Profile,
    admin_source: &str,
    split: bool,
) -> Result<NameParts, String> {
    // Every stored name is valid text (TG-40): `naming::tidy_text` made it so in every build.
    for p in rows {
        for n in p.names.iter().filter(|n| fits(&n.text)) {
            if let Some(f) = teigeodata_names::text::flaw(&n.text) {
                return Err(format!("{}: the name {:?} is {f}", p.key, n.text));
            }
        }
    }
    let langs = if split {
        LanguageParts::of(rows.iter().map(|p| {
            p.names
                .iter()
                .filter(|n| fits(&n.text))
                .map(|n| (tags(n).0, n.text.len()))
        }))
    } else {
        LanguageParts::default()
    };
    let parts = langs.parts();

    let mut maps: Vec<Maps> = parts.iter().map(|_| Maps::default()).collect();
    for (row, p) in rows.iter().enumerate() {
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        for (i, nm, _) in placed(p, &langs) {
            if let Some(m) = maps.get_mut(i) {
                add_keys(m, (&nm.text, nm.origin), row, profile);
            }
        }
    }
    let mut importance: Vec<u8> = rows.iter().map(|p| importance(p)).collect();
    let shared = shared_keys(rows, &maps, is_city);
    below_their_city(rows, shared.values(), &mut importance);
    let shared = shared_keys(rows, &maps, |p| p.kind == PlaceKind::Country);
    below_their_country(rows, shared.values(), &mut importance);
    numbered_low(rows, &mut importance);
    let rules = query_rules(profile);
    let units: Vec<u8> = rows
        .iter()
        .map(|p| profile.unit_of(admin_source, &p.key, p.admin_level))
        // A type no abbreviation names cannot be asked for: no column value for it.
        .map(|u| {
            let named = usize::from(u)
                .checked_sub(1)
                .and_then(|i| profile.units.get(i))
                .is_some_and(|t| !t.abbreviations.is_empty());
            if named { u } else { 0 }
        })
        .collect();
    let base = search::Extra {
        rules: (!rules.is_empty()).then_some(rules.as_slice()),
        units: if units.iter().any(|&u| u > 0) {
            &units
        } else {
            &[]
        },
        part: false,
    };
    let rest = search::Extra {
        part: true,
        ..search::Extra::default()
    };

    let mut out = NameParts {
        names: Vec::with_capacity(parts.len()),
        search: Vec::with_capacity(parts.len()),
        importance: Vec::new(),
    };
    let (mut flat, mut ends): (Vec<NameRecord<'_>>, Vec<usize>) = (Vec::new(), Vec::new());
    for (i, (&part, map)) in parts.iter().zip(&mut maps).enumerate() {
        flat.clear();
        ends.clear();
        for p in rows {
            flat.extend(
                placed(p, &langs)
                    .filter(|&(at, _, stored)| at == i && stored)
                    .map(|(_, nm, _)| record(nm)),
            );
            ends.push(flat.len());
        }
        let refs: Vec<&[NameRecord<'_>]> = ends
            .iter()
            .scan(0, |start, &end| {
                let r = flat.get(*start..end).unwrap_or_default();
                *start = end;
                Some(r)
            })
            .collect();
        let (body, extra) = if part.is_base() {
            (names::encode(&refs), &base)
        } else {
            (names::encode_part(&refs), &rest)
        };
        out.names.push((part, body.map_err(|e| e.to_string())?));
        drop(refs);
        // Each part's maps are freed once encoded.
        let map = std::mem::take(map);
        let body = search::encode_maps_with(&map, &importance, extra).map_err(|e| e.to_string())?;
        out.search.push((part, body));
    }
    out.importance = importance;
    Ok(out)
}

/// Each name of `p` with the index of its part in `langs.parts()` and whether it is stored
/// (fits), in the place's order; the first stored name is the canonical one.
fn placed<'p>(
    p: &'p Place,
    langs: &LanguageParts,
) -> impl Iterator<Item = (usize, &'p super::PlaceName, bool)> {
    let mut first = true;
    let parts = langs.parts();
    p.names.iter().map(move |nm| {
        let stored = fits(&nm.text);
        let part = langs.part_of(tags(nm).0, stored && first);
        first &= !stored;
        (parts.binary_search(&part).unwrap_or(0), nm, stored)
    })
}

/// The record of a stored name.
fn record(nm: &super::PlaceName) -> NameRecord<'_> {
    let (lang, script) = tags(nm);
    NameRecord {
        text: &nm.text,
        lang,
        script,
        kind: nm.kind,
        rule: nm.origin.code(),
        ..NameRecord::default()
    }
}

/// The SUBSTRING section of each NAMES part (D-199, ADR-0040): the word suffixes of every name
/// it holds, folded, with the base SEARCH's importance, through the format's one builder
/// ([`search::substring_from_names`]), so a device that derives the index writes these bytes.
pub(super) fn substring_sections(
    names: &[(Part, Vec<u8>)],
    importance: &[u8],
) -> Result<Vec<(Part, Vec<u8>)>, String> {
    let n = importance.len() as u64;
    names
        .iter()
        .map(|(part, body)| {
            let section = teigeodata_format::Section::unpacked(Kind::NAMES, n, body);
            let names = Names::open(&section).map_err(|e| e.to_string())?;
            let built = if part.is_base() {
                search::substring_from_names(&names, importance, &substring_keys_of)
            } else {
                search::substring_part_from_names(&names, importance, &substring_keys_of)
            };
            Ok((*part, built.map_err(|e| e.to_string())?))
        })
        .collect()
}

/// The substring keys of a name text: its fold's word suffixes (D-199).
pub(crate) fn substring_keys_of(text: &str, out: &mut dyn FnMut(&str)) {
    substring_keys(&fold(text), out);
}

/// The country's query rules for SEARCH (D-120): its phonetic key, unit-type abbreviations,
/// droppable suffixes, spelling conventions (D-233) and native generics with each Latin spelling.
fn query_rules(profile: &Profile) -> Vec<Rule<'_>> {
    let mut rules: Vec<Rule<'_>> = Vec::new();
    if let Some(n) = &profile.phonetic_name {
        rules.push(Rule::Phonetic(n));
    }
    // A query ending in a unit type's abbreviation or its one-word native name ("भक्तपुर
    // नगरपालिका") names that type; one ending in a level's ("कैलाली जिल्ला") drops it (D-243).
    for (i, u) in profile.units.iter().enumerate() {
        let Some(unit) = u8::try_from(i + 1).ok().filter(|&u| u < LEVEL_WORD) else {
            break;
        };
        let words = u.abbreviations.iter().map(super::Term::folded).chain(
            u.native
                .iter()
                .map(|n| n.folded.as_str())
                .filter(|w| !w.is_empty() && !w.contains(' ')),
        );
        for abbreviation in words {
            rules.push(Rule::Unit { abbreviation, unit });
        }
    }
    rules.extend(profile.level_words.iter().map(|w| Rule::Unit {
        abbreviation: w,
        unit: LEVEL_WORD,
    }));
    rules.extend(profile.droppable.iter().map(|d| Rule::Drop(d)));
    rules.extend(
        profile
            .spellings
            .iter()
            .map(|(from, to)| Rule::Spelling { from, to }),
    );
    for (native, spellings) in &profile.native {
        rules.extend(spellings.iter().map(|s| Rule::Native {
            native,
            spelling: s,
        }));
    }
    rules
}

/// An Ed25519 signing key from a file of 64 hex digits (its 32-byte seed).
pub(super) fn signing_key(path: &Path) -> Result<ed25519_dalek::SigningKey, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let hex = text.trim();
    let mut seed = [0_u8; 32];
    if hex.len() != 64 {
        return Err(format!("{}: expected 64 hex digits", path.display()));
    }
    for (i, b) in seed.iter_mut().enumerate() {
        *b = hex
            .get(2 * i..2 * i + 2)
            .and_then(|d| u8::from_str_radix(d, 16).ok())
            .ok_or_else(|| format!("{}: not hex", path.display()))?;
    }
    Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
}

/// Opens the written pack with the reader, checks every section, and compares spot queries
/// with the input: every place's ID, point, parent, canonical name, exact search and nearest
/// place, and every zone at its own point.
fn verify(
    bytes: &[u8],
    rows: &[&Place],
    (want_ids, moved): (&[PlaceId], &[(PlaceId, Option<PlaceId>)]),
    input: &Input<'_>,
    key: Option<&ed25519_dalek::SigningKey>,
    report: &mut String,
) -> Result<(), String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let p = Pack::open(bytes).map_err(e)?;
    p.verify_sections().map_err(e)?;
    if let Some(k) = key {
        p.verify_signature(&[k.verifying_key()]).map_err(e)?;
    }
    let section = |kind| p.section(kind).ok_or(format!("no {kind} section"));
    let places = Places::open(&section(Kind::PLACES)?).map_err(e)?;
    places.check().map_err(e)?;
    let hier = Hierarchy::open(&section(Kind::HIERARCHY)?).map_err(e)?;
    hier.check().map_err(e)?;
    let ids = IdMap::open(&section(Kind::IDMAP)?).map_err(e)?;
    ids.check().map_err(e)?;
    for (row, want) in want_ids.iter().enumerate() {
        if ids.id(row) != Some(*want) {
            return Err(format!("row {row}: the ID differs from the registry's"));
        }
    }
    if let Some(s) = p.section(Kind::REDIRECTS) {
        let r = Redirects::open(&s).map_err(e)?;
        r.check(&ids).map_err(e)?;
        for &(from, to) in moved {
            let want = to.map_or(Fate::Tombstone, Fate::Redirect);
            if r.get(from) != Some(want) {
                return Err(format!("{from}: its redirect differs from the registry's"));
            }
        }
    } else if !moved.is_empty() {
        return Err("no REDIRECTS section".into());
    }
    let names = Names::open(&section(Kind::NAMES)?).map_err(e)?;
    names.check().map_err(e)?;
    let search = Search::open(&section(Kind::SEARCH)?).map_err(e)?;
    search.check().map_err(e)?;
    let parts_line = verify_name_parts(&p, rows)?;
    let index = PlaceIndex::open(&section(Kind::PLACE_INDEX)?, places).map_err(e)?;
    index.check().map_err(e)?;

    verify_rows(rows, &places, &hier, &ids, &names, &search, &index)?;
    let substring_line = verify_substring(&p, &search, rows)?;
    let geometry_line = match input.geometry {
        Some(g) => Some(super::geometry::verify(&p, rows, g)?),
        None => None,
    };
    let zones_ok = verify_zones(&p, rows, input)?;
    let rules_line = verify_tz_rules(&p, rows, input)?;
    let tz_line = verify_place_tz(&p, &places, rows, input.stated_tz, input.given.is_none())?;
    let by_kind: BTreeMap<String, usize> = rows.iter().fold(BTreeMap::new(), |mut m, r| {
        *m.entry(format!("{:?}", r.kind)).or_default() += 1;
        m
    });
    let orphans = rows
        .iter()
        .filter(|r| {
            r.parent.is_none() && !matches!(r.kind, PlaceKind::Country | PlaceKind::TimezoneArea)
        })
        .count();
    let distinct: BTreeSet<&str> = rows.iter().map(|r| r.key.as_str()).collect();
    let _ = writeln!(
        report,
        "Read back and checked: every section opens and passes `check`; all {} places keep their ID, point, parent and canonical name, are found by an exact search of that name, and are their own nearest place; {zones_ok} zones hold their own point and link to their row. Places by kind: {by_kind:?}; {orphans} below the country without a parent; {} distinct keys.",
        rows.len(),
        distinct.len(),
    );
    let _ = writeln!(report, "\n{parts_line}");
    let _ = writeln!(report, "\n{substring_line}");
    if let Some(line) = tz_line {
        let _ = writeln!(report, "\n{line}");
    }
    if let Some(line) = rules_line {
        let _ = writeln!(report, "\n{line}");
    }
    if let Some(line) = geometry_line {
        let _ = writeln!(report, "\n{line}");
    }
    let heights = p
        .section(Kind::ELEVATION)
        .map(|s| Heights::open(&s))
        .transpose()
        .map_err(e)?;
    match (input.elevation, heights) {
        (Some(d), h) => {
            let _ = writeln!(report, "\n{}", d.verify(&places, h.as_ref())?);
            if let Some(s) = p.section(Kind::DEM) {
                for line in verify_dem(&p, &s, (&places, h.as_ref()), input.args.dem_tiers.len())? {
                    let _ = writeln!(report, "\n{line}");
                }
            }
        }
        (None, None) => {}
        (None, Some(_)) => return Err("an ELEVATION section without a DEM".into()),
    }
    if let Some(s) = p.section(Kind::POSTAL) {
        let line = verify_postal(&s, rows, input)?;
        let _ = writeln!(report, "\n{line}");
    }
    Ok(())
}

/// The NAMES and SEARCH parts read back (ADR-0040): every part passes `check`, every place
/// keeps all its stored names across the NAMES parts, its canonical name first, and the parts
/// of NAMES, SEARCH and SUBSTRING are the same.
fn verify_name_parts(p: &Pack<'_>, rows: &[&Place]) -> Result<String, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let names = NameSet::open(p.parts(Kind::NAMES)).map_err(e)?;
    for n in names.parts() {
        n.check().map_err(e)?;
    }
    let search = SearchSet::open(p.parts(Kind::SEARCH)).map_err(e)?;
    let substring = SearchSet::open(p.parts(Kind::SUBSTRING)).map_err(e)?;
    for s in search.parts().iter().chain(substring.parts()) {
        s.check().map_err(e)?;
    }
    let keys = |k: Kind| p.parts(k).map(|s| s.part()).collect::<Vec<_>>();
    let parts = keys(Kind::NAMES);
    if keys(Kind::SEARCH) != parts || keys(Kind::SUBSTRING) != parts {
        return Err("NAMES, SEARCH and SUBSTRING are split into different parts".into());
    }
    let mut buf = [0_u8; TEXT_BUFFER];
    for (row, place) in rows.iter().enumerate() {
        let want: Vec<&str> = place
            .names
            .iter()
            .filter(|n| fits(&n.text))
            .map(|n| n.text.as_str())
            .collect();
        let got: Vec<String> = names
            .names(row)
            .map(|n| n.text(&mut buf).map(str::to_owned))
            .collect::<Result<_, _>>()
            .map_err(e)?;
        let mut sorted = want.clone();
        sorted.sort_unstable();
        let mut have: Vec<&str> = got.iter().map(String::as_str).collect();
        have.sort_unstable();
        if have != sorted || got.first().map(String::as_str) != want.first().copied() {
            return Err(format!(
                "{}: its names across the NAMES parts differ from the input",
                place.key
            ));
        }
    }
    let list: Vec<String> = parts.iter().map(ToString::to_string).collect();
    Ok(format!(
        "Names by language (ADR-0040): {} parts ({}); every place keeps all its names across them, its canonical name first in the base part.",
        parts.len(),
        list.join(", ")
    ))
}

/// SUBSTRING read back (D-199): `check`, SEARCH's importance row for row, and every place found
/// from the longest word suffix of its canonical name that is a key (a mid-word query).
fn verify_substring(p: &Pack<'_>, search: &Search<'_>, rows: &[&Place]) -> Result<String, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let section = p.section(Kind::SUBSTRING).ok_or("no SUBSTRING section")?;
    let sub = Search::open(&section).map_err(e)?;
    sub.check().map_err(e)?;
    if sub.rows() != rows.len() {
        return Err("SUBSTRING: not one row per place".into());
    }
    let mut keyed = 0;
    for (row, place) in rows.iter().enumerate() {
        let r = u32::try_from(row).unwrap_or(u32::MAX);
        if sub.importance(r) != search.importance(r) {
            return Err(format!(
                "row {row}: SUBSTRING's importance differs from SEARCH's"
            ));
        }
        let first = place
            .names
            .first()
            .map(|n| fold(&n.text))
            .unwrap_or_default();
        let mut longest = None;
        substring_keys(&first, |k| {
            if k.len() < 255 && longest.is_none_or(|l: &str| k.len() > l.len()) {
                longest = Some(k);
            }
        });
        let Some(key) = longest else { continue };
        let mut hit = false;
        if let Some(o) = sub.get(search::SUBSTRING, key) {
            sub.rows_of(o, |x| {
                hit |= x == r;
                if hit {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
        }
        if !hit {
            return Err(format!(
                "{}: not found from {key:?} in SUBSTRING",
                place.key
            ));
        }
        keyed += 1;
    }
    let bytes = section.bytes().len();
    let tenths = bytes * 10 / rows.len().max(1);
    Ok(format!(
        "SUBSTRING (D-199): {} keys, {bytes} B ({}.{} B per place); all {keyed} places with a word suffix of 3 or more code points in their canonical name are found from its longest one.",
        sub.keys(),
        tenths / 10,
        tenths % 10
    ))
}

/// ELEVATION (one height per row) and, when the build samples a DEM, the DEM masked to the
/// pack's outline (D-192), its coarse grid (D-225) and its terrain tiers (D-423), added to
/// `sections` and `parts`.
fn terrain(
    input: &Input<'_>,
    heights: Option<Vec<u8>>,
    rows: usize,
    (sections, parts): (&mut Vec<Body>, &mut Vec<PartBody>),
) -> Result<(), String> {
    if let Some(body) = heights {
        sections.push((Kind::ELEVATION, Encoding::TABLE, rows as u64, body));
    }
    if let Some((body, tiles)) = input
        .elevation
        .map(|e| e.masked(input.outline, input.places))
        .transpose()?
        .flatten()
    {
        // The coarse grid for small installs, its own component (D-225).
        if let Some((coarse, n)) =
            super::dem_coarse::build(&body, tiles, super::dem_coarse::DEFAULT)?
        {
            sections.push((Kind::DEM_COARSE, Encoding::TABLE, n, coarse));
        }
        parts.extend(super::dem_coarse::tiers(
            &body,
            tiles,
            &input.args.dem_tiers,
        )?);
        sections.push((Kind::DEM, Encoding::TABLE, tiles, body));
    }
    Ok(())
}

/// The pack's terrain tiers read back (D-423): as many as the build asked for, each decoding
/// whole, the base part first, every grid at a whole multiple of the DEM's spacing.
fn verify_tiers(
    p: &Pack<'_>,
    fine: &teigeodata_format::dem::Dem<'_>,
    want: usize,
) -> Result<String, String> {
    let mut lines = Vec::new();
    for s in p.sections().filter(|s| s.kind() == Kind::DEM_TIERS) {
        let d = teigeodata_format::dem::Dem::open(&s).map_err(|e| format!("DEM_TIERS: {e}"))?;
        d.check().map_err(|e| format!("DEM_TIERS: {e}"))?;
        let g = d.grid(0).ok_or("DEM_TIERS: a tier with no grid")?;
        if let Some(k) = s.part().terrain_spacing()
            && u32::from(k) != g.lat_step
        {
            return Err(format!(
                "DEM_TIERS: part {k} holds a grid at {}",
                g.lat_step
            ));
        }
        let e = super::dem_coarse::g_interp(fine, &d)?;
        lines.push(format!(
            "{}.{}″ {} B, G-INTERP added error P50 {:.1} m, P90 {:.1} m (budget {:.0} m), P99 {:.1} m over {} points",
            g.lat_step / 10,
            g.lat_step % 10,
            s.bytes().len(),
            e.p50,
            e.p90,
            e.budget,
            e.p99,
            e.n
        ));
    }
    if lines.len() != want {
        return Err(format!(
            "DEM_TIERS: {} tiers where the build asked for {want}",
            lines.len()
        ));
    }
    Ok(format!(
        "Terrain tiers (D-423): {}.",
        if lines.is_empty() {
            "none".into()
        } else {
            lines.join(", ")
        }
    ))
}

/// The pack's terrain read back: its DEM ([`verify_dem_section`]), its coarse grid (D-225)
/// and its `tiers` terrain tiers (D-423), a report line each.
fn verify_dem(
    p: &Pack<'_>,
    s: &teigeodata_format::Section<'_>,
    (places, heights): (&Places<'_>, Option<&Heights<'_>>),
    tiers: usize,
) -> Result<[String; 3], String> {
    let dem = verify_dem_section(s, places, heights)?;
    let coarse = p
        .section(Kind::DEM_COARSE)
        .ok_or("a DEM without its coarse grid (D-225)")?;
    let coarse = super::dem_coarse::verify(&coarse, s, places)?;
    let fine = teigeodata_format::dem::Dem::open(s).map_err(|e| e.to_string())?;
    Ok([dem, coarse, verify_tiers(p, &fine, tiers)?])
}

/// The pack's own DEM read back (D-192): `check`, then every row's height equals the masked
/// DEM at its stored point, so no place's terrain was masked away.
fn verify_dem_section(
    s: &teigeodata_format::Section<'_>,
    places: &Places<'_>,
    heights: Option<&Heights<'_>>,
) -> Result<String, String> {
    let dem = teigeodata_format::dem::Dem::open(s).map_err(|e| e.to_string())?;
    dem.check().map_err(|e| format!("the pack's DEM: {e}"))?;
    let line = super::elevation::verify(&dem, places, heights)
        .map_err(|e| format!("the pack's DEM: {e}"))?;
    Ok(format!(
        "DEM (D-192): {} tiles in its boxes, {} B, masked to the pack's outline and {}° around it. In it: {line}",
        dem.tiles(),
        s.bytes().len(),
        super::elevation::DEM_HALO_DEG
    ))
}

/// REGION read back: `check`, and every zone holds its own point and links to its row.
fn verify_zones(p: &Pack<'_>, rows: &[&Place], input: &Input<'_>) -> Result<usize, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let mut zones_ok = 0;
    if let Some(s) = p.section(Kind::REGION) {
        let region = Region::open(&s).map_err(e)?;
        region.check().map_err(e)?;
        for (z, place) in input.zones.places.iter().enumerate() {
            let at = Point::<E7>::from_units(place.point.1, place.point.0)
                .ok_or("a zone point is off the grid")?;
            let mut all = [0_u32; 8];
            let k = region.regions_at(at, &mut all);
            let z = u32::try_from(z).unwrap_or(u32::MAX);
            if !all.get(..k).unwrap_or_default().contains(&z) {
                return Err(format!("{}: its own point is not in the zone", place.key));
            }
            let row = region.place(z).ok_or("a zone is not linked to its place")?;
            if rows.get(row as usize).map(|r| r.key.as_str()) != Some(place.key.as_str()) {
                return Err(format!("{}: linked to the wrong row", place.key));
            }
            zones_ok += 1;
        }
    }
    Ok(zones_ok)
}

/// G-tzrules (D-196) on the written pack: a pack with timezone areas has `TZ_RULES` and the
/// manifest's `tzdb`, every area has its rules linked to its row and rebuilt as `zic` wrote
/// them, and the release is the one compiled; a pack without areas has neither.
fn verify_tz_rules(
    p: &Pack<'_>,
    rows: &[&Place],
    input: &Input<'_>,
) -> Result<Option<String>, String> {
    let tzdb = p.manifest().text(Tag::TZDB);
    let Some(s) = p.section(Kind::TZ_RULES) else {
        if input.zones.places.is_empty() && tzdb.is_none() {
            return Ok(None);
        }
        return Err("G-tzrules: timezone areas without TZ_RULES, or a tzdb tag without it".into());
    };
    let compiled = input
        .tz_rules
        .ok_or("G-tzrules: TZ_RULES with nothing compiled")?;
    let row_of: BTreeMap<&str, u32> = rows
        .iter()
        .enumerate()
        .map(|(r, p)| (p.key.as_str(), u32::try_from(r).unwrap_or(u32::MAX)))
        .collect();
    let zones: Vec<(&str, u32)> = input
        .zones
        .places
        .iter()
        .map(|z| {
            let name = super::tz_rules::zone_name(&z.key).ok_or("a zone key")?;
            let row = row_of
                .get(z.key.as_str())
                .copied()
                .ok_or("a zone has no row")?;
            Ok((name, row))
        })
        .collect::<Result<_, &str>>()?;
    let rules = teigeodata_format::tz_rules::TzRules::open(&s).map_err(|e| e.to_string())?;
    super::tz_rules::check(&rules, tzdb, &zones, compiled)?;
    Ok(Some(format!(
        "G-tzrules (D-196): all {} timezone areas have rules from tzdb {} ({} sets, {} transitions, {} B), each linked to its row and rebuilt byte for byte as `zic -b slim` wrote it.",
        zones.len(),
        compiled.version,
        rules.sets(),
        rules.transitions(),
        s.bytes().len()
    )))
}

/// The most source records whose stated timezone may differ from their place's (G-tz,
/// D-138), as a share of the records compared.
const TZ_DIFFER_MAX: f64 = 0.001;

/// `ISO_CODES` read back (D-197): `check`, and every coded row reads back its code and no other
/// row has one.
/// Each row's population and its source (D-351): a current place's count above 0 that fits
/// `u32`, modelled where `modelled` holds its key. A former unit's count is of a unit that no
/// longer exists, so it is left out, as it is from importance.
pub(super) fn populations(
    rows: &[&Place],
    modelled: &BTreeSet<String>,
) -> Vec<Option<(u32, PopulationSource)>> {
    rows.iter()
        .map(|p| {
            let n = p.population.and_then(|n| u32::try_from(n).ok())?;
            if n == 0 || p.flags & places::FLAG_FORMER != 0 {
                return None;
            }
            let source = if modelled.contains(&p.key) {
                PopulationSource::Modelled
            } else {
                PopulationSource::Stated
            };
            Some((n, source))
        })
        .collect()
}

/// COMPONENTS with the rows' populations ([`populations`]), added to `sections` when a row has
/// one; returns them, for G-pop.
fn population_section(
    rows: &[&Place],
    modelled: &BTreeSet<String>,
    sections: &mut Vec<Body>,
) -> Result<Vec<Option<(u32, PopulationSource)>>, String> {
    let people = populations(rows, modelled);
    if let Some(body) = components::encode_populations(&people).map_err(|e| e.to_string())? {
        sections.push((Kind::COMPONENTS, Encoding::TABLE, rows.len() as u64, body));
    }
    Ok(people)
}

/// COMPONENTS read back (G-pop, D-351): every row's population and source are the ones
/// written, and no row without one has one.
pub(super) fn verify_populations(
    bytes: &[u8],
    want: &[Option<(u32, PopulationSource)>],
    report: &mut String,
) -> Result<(), String> {
    let err = |e: teigeodata_format::Error| e.to_string();
    let pack = Pack::open(bytes).map_err(err)?;
    let with = want.iter().flatten().count();
    let Some(section) = pack.section(Kind::COMPONENTS) else {
        return if with == 0 {
            Ok(())
        } else {
            Err("no COMPONENTS section".into())
        };
    };
    let c = components::Components::open(&section).map_err(err)?;
    c.check().map_err(err)?;
    if c.rows() != want.len() {
        return Err("COMPONENTS is not one row per place".into());
    }
    let read = components::Populations::of(&c).ok_or("COMPONENTS has no population")?;
    for (row, w) in want.iter().enumerate() {
        if read.get(row) != w.map(|(n, s)| (n, Some(s))) {
            return Err(format!("row {row}: population {w:?} does not read back"));
        }
    }
    let modelled = want
        .iter()
        .flatten()
        .filter(|p| p.1 == PopulationSource::Modelled)
        .count();
    let _ = writeln!(
        report,
        "\nPopulation (G-pop, D-351): {with} places with a population ({} stated, {modelled} modelled), each read back; {} bytes.",
        with - modelled,
        section.bytes().len()
    );
    Ok(())
}

fn verify_iso(bytes: &[u8], want: &[(u32, IsoCode)], report: &mut String) -> Result<(), String> {
    let err = |e: teigeodata_format::Error| e.to_string();
    let pack = Pack::open(bytes).map_err(err)?;
    let places = Places::open(&pack.section(Kind::PLACES).ok_or("no PLACES")?)
        .map_err(err)?
        .len();
    let Some(section) = pack.section(Kind::ISO_CODES) else {
        return if want.is_empty() {
            Ok(())
        } else {
            Err("no ISO_CODES section".into())
        };
    };
    let t = IsoCodes::open(&section, places).map_err(err)?;
    t.check().map_err(err)?;
    if !t.iter().eq(want.iter().copied()) {
        return Err("ISO_CODES differs from the codes written".into());
    }
    for &(row, code) in want {
        if t.get(row) != Some(code) {
            return Err(format!("row {row}: ISO code {code} does not read back"));
        }
    }
    let countries = want.iter().filter(|c| c.1.is_country()).count();
    let _ = writeln!(
        report,
        "\nISO 3166 codes (G-iso, D-197): {} rows coded ({countries} country, {} units), each read back; {} bytes.",
        want.len(),
        want.len() - countries,
        section.bytes().len()
    );
    Ok(())
}

/// `PLACE_TZ` read back (D-134): `check`, one row per place, and every place's area is the
/// area REGION holds at the place's point as read back from PLACES. No REGION, no `PLACE_TZ`.
/// G-tz (D-138): each source record that states a timezone is compared with its place's;
/// at most [`TZ_DIFFER_MAX`] of them may differ. G-tz is a gate on the country's records, so
/// it fails only the country pack (`gate`): a split build's part (D-191) holds a subset of the
/// same records, reports its share, and is proved equal to the country pack, timezone areas
/// included, by `split::check`.
fn verify_place_tz(
    p: &Pack<'_>,
    places: &Places<'_>,
    rows: &[&Place],
    stated: &BTreeMap<String, String>,
    gate: bool,
) -> Result<Option<String>, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let (tz, zones) = match (p.section(Kind::PLACE_TZ), p.section(Kind::REGION)) {
        (None, _) => return Ok(None),
        (Some(_), None) => return Err("a PLACE_TZ section without REGION".into()),
        (Some(t), Some(r)) => (
            teigeodata_format::place_tz::PlaceTz::open(&t).map_err(e)?,
            Region::open(&r).map_err(e)?,
        ),
    };
    tz.check().map_err(e)?;
    if tz.len() != places.len() {
        return Err(format!(
            "PLACE_TZ has {} rows, PLACES {}",
            tz.len(),
            places.len()
        ));
    }
    let mut with = 0_usize;
    let (mut agree, mut none) = (0_usize, 0_usize);
    let mut differ: Vec<String> = Vec::new();
    for row in 0..places.len() {
        let at = places.point(row).ok_or("a row without a point")?;
        let want = zones.region(at.to_e7()).and_then(|z| zones.place(z));
        let got = tz.get(row);
        if got != want {
            return Err(format!(
                "row {row} at {at}: PLACE_TZ {got:?}, REGION {want:?}"
            ));
        }
        with += usize::from(got.is_some());
        let zone = got
            .and_then(|z| rows.get(z as usize))
            .and_then(|z| z.names.first())
            .map(|n| n.text.as_str());
        let place = rows.get(row).ok_or("a row without its place")?;
        for k in &place.sources {
            let Some(s) = stated.get(k) else { continue };
            match zone {
                Some(z) if z == s => agree += 1,
                Some(z) => differ.push(format!("{k} states {s}, its place {z}")),
                None => none += 1,
            }
        }
    }
    let compared = agree + differ.len();
    #[expect(clippy::cast_precision_loss, reason = "counts far below 2^52")]
    let share = differ.len() as f64 / compared.max(1) as f64;
    let mut line = format!(
        "Timezones: all {} places agree with REGION at their stored point ({with} in one of {} areas). G-tz: of {compared} source records that state a timezone and whose place has one, {agree} agree and {} differ ({:.3}%, at most {:.1}%); {none} records' places have none.",
        places.len(),
        tz.zones(),
        differ.len(),
        share * 100.0,
        TZ_DIFFER_MAX * 100.0,
    );
    if !differ.is_empty() {
        let _ = write!(
            line,
            " First: {}.",
            differ
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    if share > TZ_DIFFER_MAX && gate {
        return Err(line);
    }
    Ok(Some(line))
}

/// POSTAL read back: `check`, then every input code is found in its own scheme at its unit's
/// row with its kind, and is among that row's codes in the place index.
fn verify_postal(
    s: &teigeodata_format::Section<'_>,
    rows: &[&Place],
    input: &Input<'_>,
) -> Result<String, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let post = Postal::open(s, rows.len()).map_err(e)?;
    post.check().map_err(e)?;
    let entries = input.postal.map_or(&[][..], |p| p.entries.as_slice());
    let row_of: BTreeMap<&str, u32> = rows
        .iter()
        .enumerate()
        .map(|(r, p)| (p.key.as_str(), u32::try_from(r).unwrap_or(u32::MAX)))
        .collect();
    for entry in entries {
        let row = row_of
            .get(entry.unit.as_str())
            .copied()
            .ok_or_else(|| format!("{}: no row", entry.unit))?;
        let mut key = None;
        post.lookup(&entry.code, Some(&entry.scheme), |o| {
            key = Some(o);
            ControlFlow::Break(())
        });
        let o = key.ok_or_else(|| format!("postal {}: not found", entry.code))?;
        let found = post.records_of(o).find(|&r| {
            post.record(r)
                .is_some_and(|x| x.place == row && x.kind == entry.kind)
        });
        let rec = found.ok_or_else(|| format!("postal {}: not at {}", entry.code, entry.unit))?;
        let mut indexed = false;
        post.records_at(row, |r| {
            indexed = r == rec;
            if indexed {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        if !indexed {
            return Err(format!(
                "postal {}: missing from the place index",
                entry.code
            ));
        }
    }
    let schemes: Vec<&str> = post.schemes().into_iter().map(|s| s.name()).collect();
    Ok(format!(
        "POSTAL: {} codes in {} keys, schemes {schemes:?}; every code is found at its unit's row with its kind, and through the place index.",
        post.records(),
        post.keys()
    ))
}

/// Every place keeps its ID, point, parent and canonical name, is found by an exact search of
/// that name, and is its own nearest place.
pub(super) fn verify_rows(
    rows: &[&Place],
    places: &Places<'_>,
    hier: &Hierarchy<'_>,
    ids: &IdMap<'_>,
    names: &Names<'_>,
    search: &Search<'_>,
    index: &PlaceIndex<'_>,
) -> Result<(), String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let row_of: BTreeMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(r, p)| (p.key.as_str(), r))
        .collect();
    let mut buf = [0_u8; TEXT_BUFFER];
    let (mut found, mut nearest_self) = (0_usize, 0_usize);
    let mut missed: Vec<String> = Vec::new();
    let mut out = [Neighbour::default(); 1];
    for (row, place) in rows.iter().enumerate() {
        let id = ids.id(row).ok_or("a row has no ID")?;
        if ids.row(id) != Some(row) {
            return Err(format!("row {row}: its ID does not lead back to it"));
        }
        if places.point(row) != Some(e6(place.point)?) {
            return Err(format!("row {row}: the point differs"));
        }
        let want_parent = place.parent.as_deref().and_then(|k| row_of.get(k).copied());
        if hier.parent(row) != want_parent {
            return Err(format!("row {row} ({}): the parent differs", place.key));
        }
        let canonical = names.canonical(row).ok_or("a place has no name")?;
        let text = canonical.text(&mut buf).map_err(e)?;
        let first = place
            .names
            .first()
            .map(|n| n.text.as_str())
            .unwrap_or_default();
        if text != first {
            return Err(format!(
                "row {row}: canonical name {text:?}, expected {first:?}"
            ));
        }
        let mut hit = false;
        if let Some(o) = search.get(EXACT, &fold(first)) {
            search.rows_of(o, |r| {
                hit |= r as usize == row;
                if hit {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
        }
        if !hit && missed.len() < 5 {
            missed.push(format!("{} {first:?} (fold {:?})", place.key, fold(first)));
        }
        found += usize::from(hit);
        let at = e6(place.point)?;
        if index.nearest(at, &mut out) == 1 {
            let other = out.first().and_then(|n| places.point(n.row));
            nearest_self += usize::from(other == Some(at));
        }
    }
    if found != rows.len() {
        return Err(format!(
            "{} of {} places are not found by their canonical name: {}",
            rows.len() - found,
            rows.len(),
            missed.join(", ")
        ));
    }
    if nearest_self != rows.len() {
        return Err("a place's nearest place is not at its own point".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        CITY_RANK, FORMER, below_their_city, below_their_country, build_id, importance, is_city,
        rank_of,
    };
    use crate::build::Place;
    use std::collections::{BTreeMap, BTreeSet};
    use teigeodata_core::PlaceKind;
    use teigeodata_format::components;
    use teigeodata_format::places;
    use teigeodata_format::{Encoding, Kind, Writer};

    fn place(kind: PlaceKind, admin_level: u8, rank: u8, population: Option<i64>) -> Place {
        Place {
            key: String::new(),
            kind,
            admin_level,
            flags: 0,
            class: 0,
            point: (0, 0),
            names: Vec::new(),
            population,
            rank,
            parent: None,
            sources: Vec::new(),
        }
    }

    #[test]
    fn a_unit_named_by_number_ranks_below_a_settlement() {
        let named = |key: &str, level, parent: Option<&str>, names: &[&str]| {
            let mut p = place(PlaceKind::Admin, level, 0, Some(5_000));
            p.key = key.into();
            p.parent = parent.map(Into::into);
            p.names = names
                .iter()
                .map(|t| crate::build::PlaceName {
                    text: (*t).into(),
                    lang: None,
                    kind: None,
                    origin: crate::build::Origin::default(),
                })
                .collect();
            p
        };
        let list = [
            named("m", 3, None, &["Kirtipur", "कीर्तिपुर"]),
            named("w3", 4, Some("m"), &["Kirtipur-3", "कीर्तिपुर-३"]),
            named("w4", 4, Some("m"), &["कीर्तिपुर-४"]),
            named("other", 4, Some("m"), &["Kirtipur East"]),
            named("dash", 4, Some("m"), &["Kirtipur-"]),
            named("loose", 4, None, &["Kirtipur-5"]),
        ];
        let rows: Vec<&Place> = list.iter().collect();
        let mut imp: Vec<u8> = rows.iter().map(|p| importance(p)).collect();
        let before = imp.clone();
        super::numbered_low(&rows, &mut imp);
        let settlement = importance(&place(PlaceKind::Settlement, 0, 0, None));
        assert!(imp[1] < settlement && imp[2] < settlement, "{imp:?}");
        assert_eq!(imp[1], super::NUMBERED);
        for i in [0, 3, 4, 5] {
            assert_eq!(imp[i], before[i], "row {i}");
        }
    }

    #[test]
    fn populations_keep_current_counts_and_mark_the_modelled_ones() {
        use teigeodata_format::components::PopulationSource::{Modelled, Stated};
        let keyed = |key: &str, population, flags| {
            let mut p = place(PlaceKind::Admin, 3, 0, population);
            p.key = key.into();
            p.flags = flags;
            p
        };
        let list = [
            keyed("stated", Some(1_200), 0),
            keyed("modelled", Some(800), 0),
            keyed("none", None, 0),
            keyed("zero", Some(0), 0),
            keyed("former", Some(5_000), places::FLAG_FORMER),
            keyed("too-many", Some(i64::from(u32::MAX) + 1), 0),
        ];
        let rows: Vec<&Place> = list.iter().collect();
        let modelled: BTreeSet<String> = ["modelled".to_string()].into();
        let got = super::populations(&rows, &modelled);
        assert_eq!(
            got,
            [
                Some((1_200, Stated)),
                Some((800, Modelled)),
                None,
                None,
                None,
                None
            ]
        );
        // Written, read back, and a changed one refused.
        let body = components::encode_populations(&got).unwrap().unwrap();
        let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
        w.section_bytes(Kind::COMPONENTS, Encoding::TABLE, got.len() as u64, &body)
            .unwrap();
        let bytes = w.layout(false).unwrap().assemble(&[&body]).unwrap();
        let mut report = String::new();
        super::verify_populations(&bytes, &got, &mut report).unwrap();
        assert!(
            report.contains("2 places with a population (1 stated, 1 modelled)"),
            "{report}"
        );
        let mut other = got.clone();
        other[0] = Some((1_201, Stated));
        assert!(super::verify_populations(&bytes, &other, &mut report).is_err());
        other[0] = None;
        assert!(super::verify_populations(&bytes, &other, &mut report).is_err());
    }

    #[test]
    fn a_unit_ranks_below_the_city_of_its_name_inside_it() {
        // Region "Tokyo" holds district "Shinjuku", which holds the capital "Tokyo"; region
        // "Kyoto" holds a town "Kyoto"; region "Osaka" does not hold the city "Osaka";
        // municipality "Damak" holds the city "Damak" (a lower unit is left alone); district
        // "Varanasi" holds the city "Varanasi" (D-264), and district "Hilsa" holds a town
        // "Hilsa" (a town is no city).
        let keyed = |key: &str, mut p: Place, parent: Option<&str>| {
            p.key = key.into();
            p.parent = parent.map(Into::into);
            p
        };
        let rows = [
            keyed(
                "r:tokyo",
                place(PlaceKind::Admin, 1, 0, Some(14_000_000)),
                None,
            ),
            keyed(
                "d:shinjuku",
                place(PlaceKind::Admin, 2, 0, None),
                Some("r:tokyo"),
            ),
            keyed(
                "c:tokyo",
                place(PlaceKind::Settlement, 0, 3, Some(2_000_000)),
                Some("d:shinjuku"),
            ),
            keyed("r:kyoto", place(PlaceKind::Admin, 1, 0, None), None),
            keyed(
                "c:kyoto",
                place(PlaceKind::Settlement, 0, 2, Some(400_000)),
                Some("r:kyoto"),
            ),
            keyed("r:osaka", place(PlaceKind::Admin, 1, 0, None), None),
            keyed(
                "m:damak",
                place(PlaceKind::Admin, 3, 0, Some(1_000_000)),
                None,
            ),
            keyed(
                "c:damak",
                place(PlaceKind::Settlement, 0, 3, Some(75_000)),
                Some("m:damak"),
            ),
            keyed(
                "c:osaka",
                place(PlaceKind::Settlement, 0, 3, Some(2_700_000)),
                None,
            ),
            keyed("d:varanasi", place(PlaceKind::Admin, 2, 0, None), None),
            keyed(
                "c:varanasi",
                place(PlaceKind::Settlement, 0, 3, Some(120_000)),
                Some("d:varanasi"),
            ),
            keyed("d:hilsa", place(PlaceKind::Admin, 2, 0, None), None),
            keyed(
                "c:hilsa",
                place(PlaceKind::Settlement, 0, 2, Some(50_000)),
                Some("d:hilsa"),
            ),
        ];
        let refs: Vec<&Place> = rows.iter().collect();
        let exact: BTreeMap<String, BTreeSet<u32>> = [
            ("tokyo", vec![0, 2]),
            ("shinjuku", vec![1]),
            ("kyoto", vec![3, 4]),
            ("damak", vec![6, 7]),
            ("osaka", vec![5, 8]),
            ("varanasi", vec![9, 10]),
            ("hilsa", vec![11, 12]),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.into_iter().collect()))
        .collect();
        let before: Vec<u8> = refs.iter().map(|p| importance(p)).collect();
        assert!(before[0] > before[2], "the region first without the rule");
        assert!(
            before[6] > before[7],
            "the municipality first without the rule"
        );
        let mut after = before.clone();
        below_their_city(&refs, exact.values(), &mut after);
        assert!(
            before[9] > before[10],
            "the district first without the rule"
        );
        assert_eq!(after[0], before[2] - 1, "the region just below its city");
        assert_eq!(after[9], before[10] - 1, "the district just below its city");
        assert_eq!(
            after[1..9],
            before[1..9],
            "the rest unchanged (a town, a city outside, a municipality)"
        );
        assert_eq!(
            after[10..],
            before[10..],
            "the city, a town's district and the town"
        );
    }

    #[test]
    fn a_place_ranks_below_the_country_of_its_name_inside_it() {
        // Country "Luxembourg" holds canton "Luxembourg", which holds the capital; a city
        // "Luxembourg" elsewhere (no parent) is left alone.
        let keyed = |key: &str, mut p: Place, parent: Option<&str>| {
            p.key = key.into();
            p.parent = parent.map(Into::into);
            p
        };
        let rows = [
            keyed("k:lu", place(PlaceKind::Country, 0, 0, Some(650_000)), None),
            keyed(
                "u:lu",
                place(PlaceKind::Admin, 1, 0, Some(200_000)),
                Some("k:lu"),
            ),
            keyed(
                "c:lu",
                place(PlaceKind::Settlement, 0, 4, Some(130_000)),
                Some("u:lu"),
            ),
            keyed(
                "c:other",
                place(PlaceKind::Settlement, 0, 4, Some(5_000_000)),
                None,
            ),
        ];
        let refs: Vec<&Place> = rows.iter().collect();
        let set: BTreeSet<u32> = [0, 1, 2, 3].into_iter().collect();
        let before: Vec<u8> = refs.iter().map(|p| importance(p)).collect();
        assert!(before[2] > before[0], "the capital first without the rule");
        let mut after = before.clone();
        below_their_country(&refs, std::iter::once(&set), &mut after);
        assert_eq!(after[0], before[0], "the country keeps its importance");
        assert_eq!(
            after[2],
            before[0] - 1,
            "the capital just below its country"
        );
        assert!(after[1] < after[0], "the canton below its country");
        assert_eq!(after[3], before[3], "a namesake outside is left alone");
    }

    #[test]
    fn populations_weigh_units_and_make_big_places_cities() {
        // D-266: a populated place of a million is a city (rank 3) whatever its class.
        let ppl = |n| place(PlaceKind::Settlement, 0, 0, Some(n));
        assert_eq!(rank_of(&ppl(1_000_000)), CITY_RANK);
        assert_eq!(rank_of(&ppl(999_999)), 0);
        assert!(is_city(&ppl(8_000_000)));
        // A unit without a population counts as a typical one of its level.
        let unit = |l, n| importance(&place(PlaceKind::Admin, l, 0, n));
        assert_eq!(unit(1, None), unit(1, Some(1_000_000)));
        assert_eq!(unit(2, None), unit(2, Some(200_000)));
        assert_eq!(unit(3, None), 45, "a local level keeps D-124's base");
        // A region of 450 people ranks below a city of 1.2 million; one of 39 million above it.
        let varanasi = importance(&place(PlaceKind::Settlement, 0, 3, Some(1_200_000)));
        assert!(unit(1, Some(450)) < varanasi);
        assert!(unit(1, Some(39_000_000)) > varanasi);
        // A country weighs its people on the same scale.
        let india = importance(&place(PlaceKind::Country, 0, 0, Some(1_400_000_000)));
        assert!(india < 255 && india > unit(1, Some(39_000_000)));
    }

    #[test]
    fn a_city_outranks_a_municipality_and_a_village_does_not() {
        let settlement = |rank| importance(&place(PlaceKind::Settlement, 0, rank, None));
        let municipality = importance(&place(PlaceKind::Admin, 4, 0, None));
        assert_eq!([0, 1, 2, 3, 4].map(settlement), [30, 30, 30, 44, 54]);
        // A city's record beats the municipality of its name; a town's or village's does not.
        assert!(settlement(3) > 40 && settlement(2) < municipality);
        // An unknown rank adds nothing; population adds 5·log10.
        assert_eq!(settlement(9), 30);
        assert_eq!(
            importance(&place(PlaceKind::Settlement, 0, 3, Some(100_000))),
            44 + 25
        );
        let mut former = place(PlaceKind::Settlement, 0, 4, Some(1_000_000));
        former.flags = places::FLAG_FORMER;
        assert_eq!(importance(&former), FORMER);
    }

    /// G-det: a first build (`--fresh-ids`) and its rebuild from the registry it wrote carry
    /// the same IDs, so they get the same build ID; other IDs or other arguments do not.
    #[test]
    fn the_build_id_ignores_where_the_registry_was_read_from() {
        let parse = |extra: &[&str]| {
            let mut v: Vec<String> = [
                "np",
                "--release",
                "2026.11.0",
                "--admin",
                "codab-np-geojson",
            ]
            .iter()
            .map(ToString::to_string)
            .collect();
            v.extend(extra.iter().map(ToString::to_string));
            v.push("geonames-np".into());
            crate::build::Args::parse(&v).unwrap()
        };
        let (fresh, rebuild) = (
            parse(&[]),
            parse(&["--ids", "data/build/pack/np/np-ids-main.tsv"]),
        );
        let registry = "serial\tstate\tkeys\n1\tmain\tgeonames:1\n";
        assert_eq!(
            build_id(b"lock", &fresh, registry),
            build_id(b"lock", &rebuild, registry)
        );
        assert_ne!(
            build_id(b"lock", &fresh, registry),
            build_id(
                b"lock",
                &fresh,
                "serial\tstate\tkeys\n2\tmain\tgeonames:1\n"
            )
        );
        assert_ne!(
            build_id(b"lock", &fresh, registry),
            build_id(b"lock", &parse(&["--lite"]), registry)
        );
    }
}
