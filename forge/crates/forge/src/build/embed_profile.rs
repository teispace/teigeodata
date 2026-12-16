//! `forge embed --profile <name>`: an embedded layer built from a consumer's profile (TG-12,
//! D-213).
//!
//! A profile is a data file, `data/embed/<name>.yaml`, never code. It names:
//! - `build`: `lite` or `main`;
//! - `components`: what the layer carries (the [component](teigeodata_format::component) names;
//!   each brings what it needs);
//! - `languages`: the name languages every place keeps beside its canonical name, each a BCP 47
//!   language with an optional script (`ne-Deva` keeps Nepali in Devanagari, not a
//!   romanisation tagged `ne`); empty keeps every name;
//! - `machine_names`: `keep` (the default) or `drop` the names a program wrote (a
//!   romanisation, a transliteration or a donor label, D-227) beside the canonical name, which
//!   is always kept; every kept name carries its origin, so an app can show machine names apart;
//! - `countries`: per country code, `rows: slice` (the country's baseline slice, `forge
//!   baseline`) or `rows: all` (every place of its pack, with the pack's IDs, so installing the
//!   pack later changes nothing a person chose), an optional outline `tolerance_m`, and
//!   `outlines: none` to leave its boundaries out (its places keep everything else);
//! - `world`: the world part's city list (`geonames-cities5000` for cities of 5,000 or more,
//!   TG-13), the default list when absent, or `none` for a layer of its countries alone
//!   (TG-27); `world_tolerance_m` and `world_outlines` cut the world part's boundaries as a
//!   country's (TG-26);
//! - per part, `build` (`world_build` for the world part: a part from the other build than the
//!   layer's, keeping that build's IDs) and `keep` (only rows of some `kinds`, units to
//!   `max_level`, settlements of `min_population` or more, without former units when `former:
//!   false`; `world_keep` for the world part, TG-35). The world part leaves out the rows of a
//!   country whose part comes from another build: lite and main serials are two lines and may
//!   collide (D-368);
//! - `wire_kb`: the layer's budget on the wire (the transport asset, zstd 19).
//!
//! The world part comes first, then the countries by code; a later part's row replaces an
//! earlier one of the same ID ([`extract::merge`]). SUBSTRING, when asked for, is rebuilt from
//! the merged NAMES with the format's one builder, the same bytes a device derives.
//! `dem-coarse` carries every part's coarse terrain grid, codes copied (D-225). REDIRECTS carries
//! every part's retired IDs whose survivor is in the layer, and its tombstones (D-382), so an ID
//! kept from an earlier release still answers.
//!
//! Gates: every ID of every part is one row with the last part's point and ISO code; the pack
//! reads back verified with valid geometry; the transport asset fits `wire_kb`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

use serde::Deserialize;
use teigeodata_core::PlaceKind;
use teigeodata_format::arcs::Arcs;
use teigeodata_format::component::{Component, Components};
use teigeodata_format::components::{Components as Fields, Populations};
use teigeodata_format::extract::{self, NameRule, Part};
use teigeodata_format::idmap::IdMap;
use teigeodata_format::names::{NameRecord, Names, Tag};
use teigeodata_format::places::{FLAG_FORMER, Places};
use teigeodata_format::search::{self, Search};
use teigeodata_format::{Encoding, Kind, Pack};
use teigeodata_sync::measure::Measured;
use teigeodata_sync::transport;

use super::Profile;

/// A part's search keyer: the key function its pack was built with.
type Keyer<'a> = Box<dyn Fn(&str, super::Origin, u32, &mut search::Maps) + 'a>;

/// A consumer's profile, `data/embed/<name>.yaml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// Who it is for and why, for the summary.
    about: String,
    build: String,
    components: Vec<String>,
    #[serde(default)]
    languages: Vec<String>,
    /// Whether the names a program wrote stay beside the canonical name (D-256).
    #[serde(default)]
    machine_names: Machine,
    #[serde(default)]
    countries: BTreeMap<String, Country>,
    /// The world part's city list (`forge world --cities`); the default list when absent;
    /// [`NO_WORLD`] for no world part.
    #[serde(default)]
    world: Option<String>,
    /// The fewest people a world city has, capitals aside (`forge world --min-population`,
    /// TG-35).
    #[serde(default)]
    world_min_population: Option<u64>,
    /// The world part's label chain (`forge world --labels`, D-221).
    #[serde(default)]
    world_labels: Vec<String>,
    /// The world part's alternate-names source (`forge world --alternates`, D-265).
    #[serde(default)]
    world_alternates: Option<String>,
    /// The world part's alias sources (`forge world --aliases`, D-268).
    #[serde(default)]
    world_aliases: Vec<String>,
    /// The world part's unit-population source, when not the default (`forge world
    /// --populations`, D-266).
    #[serde(default)]
    world_populations: Option<String>,
    /// The countries whose districts and towns join the world part (`forge world --towns`,
    /// D-259).
    #[serde(default)]
    world_towns: Vec<String>,
    /// The timezone source whose tzdb release compiles `tz-rules` (D-224); the world part's.
    #[serde(default)]
    tz: Option<String>,
    /// The world part's outline tolerance, as a country's `tolerance_m` (TG-26).
    #[serde(default)]
    world_tolerance_m: Option<u32>,
    /// Whether the world part keeps its boundaries (TG-26).
    #[serde(default)]
    world_outlines: Outlines,
    /// The world part's rows kept (TG-35); every row when absent.
    #[serde(default)]
    world_keep: Keep,
    /// The build the world part comes from, when not the layer's (TG-35).
    #[serde(default)]
    world_build: Option<String>,
    /// The layer's own manifest address (TG-26): with it the layer is named apart from the
    /// world part it was cut from and takes the release given by `--release`; without it the
    /// layer keeps the world part's address and release (the `baseline` profile).
    #[serde(default)]
    address: Option<String>,
    wire_kb: u64,
}

/// `outlines`: whether a part keeps its boundaries (TG-26). Without them its places keep every
/// other section; `admin_at` answers only where another part's boundaries reach.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Outlines {
    /// Kept, at the part's tolerance.
    #[default]
    Keep,
    /// Left out.
    None,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Country {
    rows: Rows,
    /// The build its part comes from, when not the layer's (TG-35).
    #[serde(default)]
    build: Option<String>,
    #[serde(default)]
    tolerance_m: Option<u32>,
    #[serde(default)]
    outlines: Outlines,
    /// Its rows kept (TG-35); every row when absent.
    #[serde(default)]
    keep: Keep,
}

/// `keep`: which rows of a part the layer keeps (TG-35). A row is kept when its kind is listed
/// (every kind when none is), a unit is no deeper than `max_level`, and a settlement has
/// `min_population` people or more (a settlement of unknown size is left out then). A kept
/// row's parent is its nearest kept ancestor ([`extract::merge`]).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Keep {
    #[serde(default)]
    kinds: Vec<String>,
    #[serde(default)]
    max_level: Option<u8>,
    #[serde(default)]
    min_population: Option<u32>,
    /// Whether former units stay (the default).
    #[serde(default = "yes")]
    former: bool,
}

impl Default for Keep {
    fn default() -> Self {
        Self {
            kinds: Vec::new(),
            max_level: None,
            min_population: None,
            former: true,
        }
    }
}

const fn yes() -> bool {
    true
}

impl Keep {
    /// Whether it keeps every row: nothing to read per row.
    fn all(&self) -> bool {
        self.kinds.is_empty()
            && self.max_level.is_none()
            && self.min_population.is_none()
            && self.former
    }

    /// The kinds it names, checked: a misspelt kind would silently keep nothing.
    fn kinds(&self) -> Result<Vec<PlaceKind>, String> {
        self.kinds
            .iter()
            .map(|k| {
                (0..=u32::from(u8::MAX))
                    .filter_map(PlaceKind::from_code)
                    .find(|p| p.name() == k)
                    .ok_or_else(|| format!("`keep`: `{k}` is not a place kind"))
            })
            .collect()
    }

    /// Whether it keeps a row of `kind` at `level` with `people`, former or not, given the
    /// checked `kinds`.
    fn keeps(
        &self,
        kinds: &[PlaceKind],
        (kind, level, people, former): (PlaceKind, u8, Option<u32>, bool),
    ) -> bool {
        (self.former || !former)
            && (kinds.is_empty() || kinds.contains(&kind))
            && (kind != PlaceKind::Admin || self.max_level.is_none_or(|m| level <= m))
            && (kind != PlaceKind::Settlement
                || self
                    .min_population
                    .is_none_or(|m| people.is_some_and(|n| n >= m)))
    }
}

/// `machine_names`: what becomes of the names a program wrote.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Machine {
    /// Kept, marked by their origin.
    #[default]
    Keep,
    /// Left out, but for a canonical name.
    Drop,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Rows {
    Slice,
    All,
}

/// One part of the layer: its name, its bytes and how it is cut.
struct Input {
    name: String,
    bytes: Vec<u8>,
    tolerance_m: Option<u32>,
    /// The country whose profile keyed its search; `None` for the world part.
    cc: Option<String>,
    /// Its rows kept.
    keep: Keep,
    /// The countries whose rows it leaves out: for the world part, those whose part comes from
    /// another build (D-368).
    without: Vec<[u8; 2]>,
}

pub(super) fn run(
    root: &Path,
    name: &str,
    key: Option<&str>,
    release: Option<&str>,
) -> Result<String, String> {
    let t = Instant::now();
    let (path, p) = read_profile(root, name)?;
    let named = layer_name(&p, release).map_err(|e| format!("{}: {e}", path.display()))?;
    let build = p.build.as_str();
    let wanted = components(&p.components).map_err(|e| format!("{}: {e}", path.display()))?;
    let inputs = inputs(root, &p, build)?;
    let packs: Vec<Pack<'_>> = inputs
        .iter()
        .map(|i| Pack::open_verified(&i.bytes).map_err(|e| format!("{}: {e}", i.name)))
        .collect::<Result<_, _>>()?;
    let langs: Vec<Wanted> = p
        .languages
        .iter()
        .map(|l| {
            language(l).ok_or_else(|| {
                format!(
                    "{}: `{l}` is not a language or language-Script tag",
                    path.display()
                )
            })
        })
        .collect::<Result<_, _>>()?;
    let profiles: Vec<Profile> = inputs
        .iter()
        .map(|i| {
            i.cc.as_deref()
                .map_or_else(|| Ok(Profile::default()), |cc| Profile::read(root, cc))
        })
        .collect::<Result<_, _>>()?;
    let keep_name =
        |_: u32, i: usize, n: &NameRecord<'_>| keeps_name(&langs, p.machine_names, i, n);
    let keyers: Vec<Keyer<'_>> = profiles
        .iter()
        .map(|pr| {
            Box::new(
                move |text: &str, origin, row: u32, maps: &mut search::Maps| {
                    super::pack::add_keys(maps, (text, origin), row, pr);
                },
            ) as Keyer<'_>
        })
        .collect();
    let rules: Vec<NameRule<'_>> = keyers
        .iter()
        .map(|k| NameRule {
            keep: &keep_name,
            keys: k.as_ref(),
        })
        .collect();
    let keeps = kept(&packs, &inputs)?;
    let lods: Vec<u8> = packs
        .iter()
        .zip(&inputs)
        .map(|(pk, i)| lod_of(pk, i.tolerance_m))
        .collect::<Result<_, _>>()?;
    // Each part's outlines on the decimal grid its level allows (TG-16, D-229).
    let snappers = snappers(&packs, &lods);
    let runs: Vec<_> = snappers
        .iter()
        .map(|s| move |a: &mut [Vec<teigeodata_core::Point<teigeodata_core::E7>>]| s.run(a))
        .collect();
    let rewrites: Vec<extract::ArcRewrite<'_>> = runs
        .iter()
        .map(|r| extract::ArcRewrite { run: r })
        .collect();
    let list: Vec<Part<'_, '_>> = packs
        .iter()
        .zip(&keeps)
        .zip(&lods)
        .zip(&rules)
        .zip(&rewrites)
        .map(|((((pack, keep), &lod), rule), rewrite)| Part {
            pack,
            keep,
            lod,
            names: (!langs.is_empty() || p.machine_names == Machine::Drop).then_some(rule),
            arcs: Some(rewrite),
        })
        .collect();
    let mut sections =
        extract::merge(&list, &super::baseline::region_options()).map_err(|e| e.to_string())?;
    sections.retain(|s| Component::of(s.0).is_none_or(|c| wanted.contains(c)));
    sections.extend(coarse_terrain(&packs, wanted)?);
    sections.extend(redirects(&packs, wanted)?);
    let tzdb = derived(root, &p, wanted, &mut sections)?;
    refuse_missing(&path, &p, &sections)?;
    let outlines = inputs
        .iter()
        .zip(&snappers)
        .fold(String::new(), |mut o, (i, s)| {
            let _ = writeln!(o, "- `{}`: {}", i.name, s.report().line(s.k));
            o
        });
    finish(
        root,
        name,
        &p,
        (&inputs, &packs, &keeps),
        &sections,
        (key, tzdb.as_deref(), named),
        (t, &outlines),
    )
}

/// The layer's own address and release, when the profile names an address: the release is
/// `--release`'s, required then; a release without an address is refused.
fn layer_name<'a>(
    p: &'a File,
    release: Option<&'a str>,
) -> Result<Option<(&'a str, &'a str)>, String> {
    match (p.address.as_deref(), release) {
        (Some(a), Some(r)) => Ok(Some((a, r))),
        (Some(a), None) => Err(format!("the layer `{a}` needs `--release <release>`")),
        (None, Some(_)) => {
            Err("`--release` names a layer with its own `address`; the profile has none".to_owned())
        }
        (None, None) => Ok(None),
    }
}

/// The profile `data/embed/<name>.yaml` and its path; its build is `lite` or `main`.
fn read_profile(root: &Path, name: &str) -> Result<(std::path::PathBuf, File), String> {
    let path = root.join("data/embed").join(format!("{name}.yaml"));
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let p: File = serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    match p.build.as_str() {
        "lite" | "main" => Ok((path, p)),
        other => Err(format!(
            "{}: build `{other}`, not lite or main",
            path.display()
        )),
    }
}

/// Each part's snap at its level of detail (TG-16, D-229).
fn snappers(packs: &[Pack<'_>], lods: &[u8]) -> Vec<crate::topo::quantize::Snapper> {
    packs
        .iter()
        .zip(lods)
        .map(|(pk, &lod)| {
            let arcs = pk.section(Kind::ARCS).and_then(|s| Arcs::open(&s).ok());
            crate::topo::quantize::Snapper::at(arcs.as_ref(), lod)
        })
        .collect()
}

/// A component the profile names must be in the layer: never silently left out.
fn refuse_missing(path: &Path, p: &File, sections: &[extract::Body]) -> Result<(), String> {
    let missing: Vec<&str> = p
        .components
        .iter()
        .filter(|n| {
            Component::from_name(n)
                .is_some_and(|c| !c.kinds().iter().any(|k| sections.iter().any(|s| s.0 == *k)))
        })
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{}: the layer would lack {} (no part carries it, or the merge does not yet)",
            path.display(),
            missing.join(", ")
        ));
    }
    Ok(())
}

/// `DEM_COARSE` of the layer when the profile asks for `dem-coarse` (D-225): every part's coarse
/// grids in one section, the tile codes copied, later parts' grids first so a part's own grid
/// answers in the halo it shares with an earlier one (as a later part's rows win).
fn coarse_terrain(packs: &[Pack<'_>], wanted: Components) -> Result<Option<extract::Body>, String> {
    if !wanted.contains(Component::DemCoarse) {
        return Ok(None);
    }
    let dems: Vec<teigeodata_format::dem::Dem<'_>> = packs
        .iter()
        .rev()
        .filter_map(|p| p.section(Kind::DEM_COARSE))
        .map(|s| teigeodata_format::dem::Dem::open(&s).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    Ok(teigeodata_format::dem::concat(&dems)
        .map_err(|e| format!("DEM_COARSE: {e}"))?
        .map(|(body, n)| (Kind::DEM_COARSE, Encoding::TABLE, n, body)))
}

/// REDIRECTS of the layer: every part's retired IDs whose survivor is a current place of the
/// layer, and its tombstones, so an ID a person kept from an earlier release still answers
/// (ADR-0008, D-382). A layer keeps every row of every part, so its current IDs are the parts'. A
/// later part's fate of a retired ID wins, as its rows do; an ID current in any part is not
/// retired. `None` when no part retires any ID or the layer has no `point`.
fn redirects(packs: &[Pack<'_>], wanted: Components) -> Result<Option<extract::Body>, String> {
    use teigeodata_format::idmap::IdMap;
    use teigeodata_format::redirects::{self, Fate, Redirects};
    if !wanted.contains(Component::Point) {
        return Ok(None);
    }
    let maps: Vec<IdMap<'_>> = packs
        .iter()
        .filter_map(|p| p.section(Kind::IDMAP))
        .map(|s| IdMap::open(&s).map_err(|e| format!("IDMAP: {e}")))
        .collect::<Result<_, _>>()?;
    let current = |id| maps.iter().any(|m| m.row(id).is_some());
    let mut fates = BTreeMap::new();
    for s in packs.iter().filter_map(|p| p.section(Kind::REDIRECTS)) {
        let r = Redirects::open(&s).map_err(|e| format!("REDIRECTS: {e}"))?;
        for (old, fate) in r.iter() {
            let new = match fate {
                Fate::Redirect(new) if current(new) => Some(new),
                Fate::Redirect(_) => continue,
                Fate::Tombstone => None,
            };
            if !current(old) {
                fates.insert(old, new);
            }
        }
    }
    if fates.is_empty() {
        return Ok(None);
    }
    let pairs: Vec<_> = fates.into_iter().collect();
    let body = redirects::encode(&pairs).map_err(|e| format!("REDIRECTS: {e}"))?;
    Ok(Some((
        Kind::REDIRECTS,
        Encoding::TABLE,
        pairs.len() as u64,
        body,
    )))
}

/// The sections the layer derives instead of merging: SUBSTRING from its names (D-218) and
/// `TZ_RULES` from tzdb (D-224); returns the tzdb release when rules were compiled.
fn derived(
    root: &Path,
    p: &File,
    wanted: Components,
    sections: &mut Vec<extract::Body>,
) -> Result<Option<String>, String> {
    if wanted.contains(Component::Substring) {
        let b = substring(sections)?;
        sections.push(b);
    }
    if !wanted.contains(Component::TzRules) {
        return Ok(None);
    }
    let tz = p.tz.as_deref().unwrap_or(super::world::DEFAULT_TZ);
    let (version, body) = tz_rules(root, tz, sections)?;
    sections.push(body);
    Ok(Some(version))
}

/// `TZ_RULES` for every timezone area of the merged layer (D-224): their zones compiled from
/// the pinned tzdb release, each linked to its area's row, and G-tzrules run on the section.
pub(super) fn tz_rules(
    root: &Path,
    tz: &str,
    sections: &[extract::Body],
) -> Result<(String, extract::Body), String> {
    let body = |k: Kind| {
        sections
            .iter()
            .find(|s| s.0 == k)
            .ok_or(format!("tz-rules needs {k}"))
    };
    let (pl, nm) = (body(Kind::PLACES)?, body(Kind::NAMES)?);
    let places = Places::open(&teigeodata_format::Section::unpacked(
        Kind::PLACES,
        pl.2,
        &pl.3,
    ))
    .map_err(|e| e.to_string())?;
    let names = Names::open(&teigeodata_format::Section::unpacked(
        Kind::NAMES,
        nm.2,
        &nm.3,
    ))
    .map_err(|e| e.to_string())?;
    let mut buf = vec![0; teigeodata_format::names::TEXT_BUFFER];
    // One link per zone name: a later part's area (a country pack's, finer than the world
    // part's) replaces an earlier one of the same zone.
    let mut zones: BTreeMap<String, u32> = BTreeMap::new();
    for row in 0..places.len() {
        if places.kind(row) != Some(PlaceKind::TimezoneArea) {
            continue;
        }
        let name = names
            .canonical(row)
            .ok_or_else(|| format!("timezone area row {row} has no name"))?;
        let text = name.text(&mut buf).map_err(|e| e.to_string())?;
        let row = u32::try_from(row).map_err(|_| "too many rows")?;
        zones.insert(text.to_owned(), row);
    }
    if zones.is_empty() {
        return Err("tz-rules: the layer has no timezone areas".into());
    }
    let lock = crate::lock::Lock::read(&root.join("data/sources.lock"))?;
    let linked: Vec<(&str, u32)> = zones.iter().map(|(n, r)| (n.as_str(), *r)).collect();
    let list: Vec<&str> = linked.iter().map(|z| z.0).collect();
    let compiled = super::tz_rules::compile_names(root, &lock, tz, &list)?;
    let b = super::tz_rules::section(&compiled, &linked)?;
    let rules = teigeodata_format::tz_rules::TzRules::open(&teigeodata_format::Section::unpacked(
        Kind::TZ_RULES,
        linked.len() as u64,
        &b,
    ))
    .map_err(|e| e.to_string())?;
    super::tz_rules::check(&rules, Some(&compiled.version), &linked, &compiled)?;
    Ok((
        compiled.version.clone(),
        (Kind::TZ_RULES, Encoding::TABLE, linked.len() as u64, b),
    ))
}

/// Writes the layer, runs its gates and writes its summary.
fn finish(
    root: &Path,
    name: &str,
    p: &File,
    (inputs, packs, keeps): (&[Input], &[Pack<'_>], &[Vec<u32>]),
    sections: &[extract::Body],
    (key, tzdb, named): (Option<&str>, Option<&str>, Option<(&str, &str)>),
    (t, outlines): (Instant, &str),
) -> Result<String, String> {
    let build = p.build.as_str();
    let out = super::embed::write(packs, sections, (key, tzdb, named), root)?;
    super::baseline::check(&out, super::embed::rows_of(sections))?;
    // A layer of no rows (only `dem-coarse`, TG-33) has no IDs to check.
    let rowless = !sections.iter().any(|s| s.0 == Kind::PLACES);
    let replaced = if rowless {
        0
    } else {
        super::embed::check_kept_ids(packs, Some(keeps), &out)?
    };
    let asset =
        transport::encode(&out, |d| zstd::bulk::compress(d, 19).ok()).map_err(|e| e.to_string())?;
    let m = Measured::of(&out, &asset).map_err(|e| e.to_string())?;
    let dir = root.join("data/build/embed");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(format!("{name}-{build}.tgd"));
    crate::make::write_atomic(&file, &out)?;
    let mut report = report(
        name,
        p,
        inputs,
        &out,
        &m,
        replaced,
        super::embed::rows_of(sections),
    );
    let _ = write!(report, "\nOutlines:\n\n{outlines}");
    let names_in = coverage(p, inputs, sections)?;
    if !names_in.is_empty() {
        let _ = write!(
            report,
            "\nPlaces with a name in each language:\n\n{names_in}"
        );
    }
    fs::write(dir.join(format!("summary-{name}-{build}.md")), &report)
        .map_err(|e| e.to_string())?;
    if m.asset > p.wire_kb * 1000 {
        return Err(format!(
            "{report}\nG-wire: the layer is {} B on the wire, over its budget of {} kB",
            m.asset, p.wire_kb
        ));
    }
    Ok(format!(
        "{report}\n→ {} in {:.1?}",
        file.strip_prefix(root).unwrap_or(&file).display(),
        t.elapsed()
    ))
}

/// A profile language: a BCP 47 language, and its script when named (`ne-Deva`), so a name
/// tagged `ne` but written in Latin (a romanisation) is not taken as a Nepali name (D-215).
struct Wanted {
    lang: Tag,
    script: Option<Tag>,
}

impl Wanted {
    fn keeps(&self, n: &NameRecord<'_>) -> bool {
        self.matches(n.lang, n.script)
    }

    fn matches(&self, lang: Option<Tag>, script: Option<Tag>) -> bool {
        lang == Some(self.lang) && self.script.is_none_or(|s| script == Some(s))
    }
}

/// Whether a place's name record `n`, its `i`th, stays in the layer: the canonical name always;
/// another when its language is wanted (any, when none is named) and, under `drop`, a person
/// wrote it.
fn keeps_name(langs: &[Wanted], machine: Machine, i: usize, n: &NameRecord<'_>) -> bool {
    i == 0
        || ((langs.is_empty() || langs.iter().any(|w| w.keeps(n)))
            && !(machine == Machine::Drop
                && teigeodata_format::names::Origin::from_code(n.rule).is_machine()))
}

/// How complete each profile language is: for each country with a pack in the profile, and
/// for the rest of the layer, the places (timezone areas left out) with a name in it, as a
/// Markdown table; empty when the profile keeps every name.
fn coverage(p: &File, inputs: &[Input], sections: &[extract::Body]) -> Result<String, String> {
    use teigeodata_format::idmap::IdMap;
    let langs: Vec<Wanted> = p.languages.iter().filter_map(|l| language(l)).collect();
    if langs.is_empty() {
        return Ok(String::new());
    }
    let section = |k: Kind| {
        sections
            .iter()
            .find(|s| s.0 == k)
            .map(|b| teigeodata_format::Section::unpacked(k, b.2, &b.3))
            .ok_or(format!("coverage needs {k}"))
    };
    let err = |e: teigeodata_format::Error| e.to_string();
    let places = Places::open(&section(Kind::PLACES)?).map_err(err)?;
    let names = Names::open(&section(Kind::NAMES)?).map_err(err)?;
    let ids = IdMap::open(&section(Kind::IDMAP)?).map_err(err)?;
    let own: Vec<&str> = inputs.iter().filter_map(|i| i.cc.as_deref()).collect();
    // Group 0 is the rest of the layer; group g > 0 is own[g - 1].
    let mut counts = vec![(0_usize, vec![0_usize; langs.len()]); own.len() + 1];
    for row in 0..places.len() {
        if places.kind(row) == Some(PlaceKind::TimezoneArea) {
            continue;
        }
        let cc = ids
            .id(row)
            .and_then(|id| id.namespace().country())
            .map(|c| String::from_utf8_lossy(&c).into_owned());
        let g = cc
            .and_then(|c| own.iter().position(|o| *o == c))
            .map_or(0, |i| i + 1);
        let Some((total, with)) = counts.get_mut(g) else {
            continue;
        };
        *total += 1;
        for (w, n) in langs.iter().zip(with.iter_mut()) {
            if names.names(row).any(|r| w.matches(r.lang(), r.script())) {
                *n += 1;
            }
        }
    }
    let mut s = format!(
        "| Places | Rows | {} |\n|---|--:|{}\n",
        p.languages.join(" | "),
        "--:|".repeat(langs.len())
    );
    let rows = counts.iter().enumerate();
    for (g, (total, with)) in rows.clone().skip(1).chain(rows.take(1)) {
        let label = g
            .checked_sub(1)
            .and_then(|i| own.get(i))
            .map_or_else(|| "the rest".to_owned(), |c| format!("`{c}`"));
        let cells: Vec<String> = with
            .iter()
            .map(|&n| {
                #[allow(clippy::cast_precision_loss, reason = "a share for display")]
                let pct = if *total == 0 {
                    0.0
                } else {
                    100.0 * n as f64 / *total as f64
                };
                format!("{n} ({pct:.1}%)")
            })
            .collect();
        let _ = writeln!(s, "| {label} | {total} | {} |", cells.join(" | "));
    }
    Ok(s)
}

/// `ne` or `ne-Deva`; `None` for anything else.
fn language(code: &str) -> Option<Wanted> {
    let mut it = code.split('-');
    let lang = Tag::new(it.next()?)?;
    let script = match it.next() {
        None => None,
        Some(s) if s.len() == 4 => Some(Tag::new(s)?),
        Some(_) => return None,
    };
    it.next().is_none().then_some(Wanted { lang, script })
}

/// The set of `names`, each with what it needs.
fn components(names: &[String]) -> Result<Components, String> {
    let list: Vec<Component> = names
        .iter()
        .map(|n| Component::from_name(n).ok_or_else(|| format!("no component `{n}`")))
        .collect::<Result<_, _>>()?;
    Ok(Components::of(&list).closed())
}

/// `world: none`: a layer of the profile's countries alone, without the world part.
const NO_WORLD: &str = "none";

/// The world part, then each country by code, as the profile cuts it.
fn inputs(root: &Path, p: &File, build: &str) -> Result<Vec<Input>, String> {
    let read = |f: &Path| fs::read(f).map_err(|e| format!("{}: {e}", f.display()));
    let mut out = Vec::new();
    if p.world.as_deref() != Some(NO_WORLD) {
        let world_build = p.world_build.as_deref().unwrap_or(build);
        if !matches!(world_build, "lite" | "main") {
            return Err(format!("world: build `{world_build}`, not lite or main"));
        }
        let mut world = world_input(root, p, world_build)?;
        world.without = p
            .countries
            .iter()
            .filter(|(_, c)| c.build.as_deref().unwrap_or(build) != world_build)
            .filter_map(|(cc, _)| <[u8; 2]>::try_from(cc.as_bytes()).ok())
            .collect();
        out.push(world);
    } else if p.countries.is_empty() {
        return Err("`world: none` with no country leaves the layer empty".to_owned());
    }
    for (cc, c) in &p.countries {
        let build = c.build.as_deref().unwrap_or(build);
        if !matches!(build, "lite" | "main") {
            return Err(format!("{cc}: build `{build}`, not lite or main"));
        }
        let f = match c.rows {
            Rows::Slice => root.join(format!(
                "data/build/baseline/{cc}/{cc}-baseline-{build}.tgd"
            )),
            Rows::All => root.join(format!("data/build/pack/{cc}/{cc}-places-{build}.tgd")),
        };
        out.push(Input {
            name: format!(
                "{cc} ({})",
                if c.rows == Rows::All { "all" } else { "slice" }
            ),
            bytes: outlined(read(&f)?, c.outlines)?,
            tolerance_m: c.tolerance_m,
            cc: Some(cc.clone()),
            keep: c.keep.clone(),
            without: Vec::new(),
        });
    }
    Ok(out)
}

/// The world part as the profile cuts it.
fn world_input(root: &Path, p: &File, build: &str) -> Result<Input, String> {
    let read = |f: &Path| fs::read(f).map_err(|e| format!("{}: {e}", f.display()));
    let extra: Vec<&str> = p
        .world_alternates
        .iter()
        .chain(
            p.world_populations
                .iter()
                .filter(|s| *s != super::world::DEFAULT_POPULATIONS),
        )
        .chain(&p.world_aliases)
        .map(String::as_str)
        .collect();
    let variant = super::world::variant(
        (
            p.world.as_deref().unwrap_or(super::world::DEFAULT_CITIES),
            p.world_min_population,
        ),
        &extra,
        &p.world_labels,
        &p.world_towns,
    );
    let world = root.join(format!(
        "data/build/baseline/world/world-baseline-{build}{variant}.tgd"
    ));
    Ok(Input {
        name: "world".into(),
        bytes: outlined(read(&world)?, p.world_outlines)?,
        tolerance_m: p.world_tolerance_m,
        cc: None,
        keep: p.world_keep.clone(),
        without: Vec::new(),
    })
}

/// Each part's kept rows ([`kept_rows`]).
fn kept(packs: &[Pack<'_>], inputs: &[Input]) -> Result<Vec<Vec<u32>>, String> {
    packs
        .iter()
        .zip(inputs)
        .map(|(pk, i)| kept_rows(pk, &i.keep, &i.without).map_err(|e| format!("{}: {e}", i.name)))
        .collect()
}

/// The rows of a part the layer keeps: by `keep`, and none of a country in `without` (its ID's
/// namespace).
fn kept_rows(p: &Pack<'_>, keep: &Keep, without: &[[u8; 2]]) -> Result<Vec<u32>, String> {
    let e = |e: teigeodata_format::Error| e.to_string();
    let places =
        Places::open(&p.section(Kind::PLACES).ok_or("a part without PLACES")?).map_err(e)?;
    let n = u32::try_from(places.len()).map_err(|_| "too many rows".to_owned())?;
    if keep.all() && without.is_empty() {
        return Ok((0..n).collect());
    }
    let kinds = keep.kinds()?;
    let ids = p
        .section(Kind::IDMAP)
        .map(|s| IdMap::open(&s))
        .transpose()
        .map_err(e)?;
    let fields = p
        .section(Kind::COMPONENTS)
        .map(|s| Fields::open(&s))
        .transpose()
        .map_err(e)?;
    let people = fields.as_ref().and_then(Populations::of);
    if keep.min_population.is_some() && people.is_none() {
        return Err("`keep` asks for a population the part does not carry".to_owned());
    }
    let mut out = Vec::new();
    for (row, r) in (0..n).zip(0_usize..) {
        let (Some(kind), Some(level)) = (places.kind(r), places.admin_level(r)) else {
            continue;
        };
        let foreign = ids
            .as_ref()
            .and_then(|m| m.id(r))
            .and_then(|id| id.namespace().country())
            .is_some_and(|cc| without.contains(&cc));
        let n = people.and_then(|p| p.get(r)).map(|(n, _)| n);
        let former = places.flags(r).is_some_and(|f| f & FLAG_FORMER != 0);
        if !foreign && keep.keeps(&kinds, (kind, level, n, former)) {
            out.push(row);
        }
    }
    Ok(out)
}

/// A part's pack as the merge takes it: as it is, or without the sections of `boundaries` and
/// `admin-index` (a part without a section gives its rows none of it, [`extract::merge`]).
fn outlined(bytes: Vec<u8>, outlines: Outlines) -> Result<Vec<u8>, String> {
    if outlines == Outlines::Keep {
        return Ok(bytes);
    }
    let pack = Pack::open_verified(&bytes).map_err(|e| e.to_string())?;
    let drop: Vec<Kind> = [Component::Boundaries, Component::AdminIndex]
        .iter()
        .flat_map(|c| c.kinds().iter().copied())
        .chain([Kind::BLOCK_HASHES])
        .collect();
    let m = pack.manifest();
    let mut w = teigeodata_format::Writer::new(m.address(), m.component(), m.release())
        .map_err(|e| e.to_string())?;
    for (tag, value) in m.entries() {
        if ![
            teigeodata_format::Tag::ADDRESS,
            teigeodata_format::Tag::COMPONENT,
            teigeodata_format::Tag::RELEASE,
        ]
        .contains(&tag)
        {
            w.manifest(tag, value).map_err(|e| e.to_string())?;
        }
    }
    let refs: Vec<(Kind, teigeodata_format::Part, Encoding, u64, &[u8])> = pack
        .sections()
        .filter(|s| !drop.contains(&s.kind()))
        .map(|s| (s.kind(), s.part(), s.encoding(), s.item_count(), s.bytes()))
        .collect();
    w.pack_parts(&refs, None).map_err(|e| e.to_string())
}

/// The level of detail of a part's outlines: the finest within `tolerance_m`, full without one.
fn lod_of(p: &Pack<'_>, tolerance_m: Option<u32>) -> Result<u8, String> {
    match (tolerance_m, p.section(Kind::ARCS)) {
        (Some(m), Some(s)) => {
            let arcs = Arcs::open(&s).map_err(|e| e.to_string())?;
            Ok(extract::lod_within(&arcs, m.saturating_mul(100)))
        }
        _ => Ok(0),
    }
}

/// SUBSTRING of the merged NAMES, ranked with the merged SEARCH's importance.
fn substring(sections: &[extract::Body]) -> Result<extract::Body, String> {
    let body = |k: Kind| {
        sections
            .iter()
            .find(|s| s.0 == k)
            .ok_or(format!("substring needs {k}"))
    };
    let (n, s) = (body(Kind::NAMES)?, body(Kind::SEARCH)?);
    let names = Names::open(&teigeodata_format::Section::unpacked(
        Kind::NAMES,
        n.2,
        &n.3,
    ))
    .map_err(|e| e.to_string())?;
    let search = Search::open(&teigeodata_format::Section::unpacked(
        Kind::SEARCH,
        s.2,
        &s.3,
    ))
    .map_err(|e| e.to_string())?;
    let importance: Vec<u8> = (0..names.len())
        .map(|r| u32::try_from(r).map(|r| search.importance(r)))
        .collect::<Result<_, _>>()
        .map_err(|_| "too many rows")?;
    let b = search::substring_from_names(&names, &importance, &super::pack::substring_keys_of)
        .map_err(|e| e.to_string())?;
    Ok((Kind::SUBSTRING, Encoding::TABLE, n.2, b))
}

fn report(
    name: &str,
    p: &File,
    inputs: &[Input],
    out: &[u8],
    m: &Measured,
    replaced: usize,
    rows: usize,
) -> String {
    let mut s = format!(
        "# Embedded layer `{name}` ({})\n\n{}\n\n",
        p.build,
        p.about.trim()
    );
    let parts: Vec<String> = inputs
        .iter()
        .map(|i| format!("{} ({} B)", i.name, i.bytes.len()))
        .collect();
    let _ = writeln!(
        s,
        "{rows} rows from {}; {replaced} rows replaced by a later part. Names: {}. \
         Disk {} B; wire {} B of {} kB.\n",
        parts.join(", "),
        match (p.languages.is_empty(), p.machine_names) {
            (true, Machine::Keep) => "every name".to_owned(),
            (true, Machine::Drop) => "every name a person wrote".to_owned(),
            (false, m) => format!(
                "the canonical name plus {}{}",
                p.languages.join(", "),
                if m == Machine::Drop {
                    ", machine names left out"
                } else {
                    ""
                }
            ),
        },
        out.len(),
        m.asset,
        p.wire_kb
    );
    s.push_str(
        "| Component | Disk B | Wire B | Download with what it needs |\n|---|--:|--:|--:|\n",
    );
    for (&c, &(raw, wire)) in &m.parts {
        let _ = writeln!(
            s,
            "| {} | {raw} | {wire} | {} |",
            c.name(),
            m.wire(Components::of(&[c]))
        );
    }
    let _ = writeln!(
        s,
        "| head, seek table, block hashes | | {} | |\n\nBLAKE3 of the layer: `{}`.",
        m.fixed + m.hashes,
        blake3::hash(out).to_hex()
    );
    s
}

#[cfg(test)]
mod tests {
    use super::{Keep, Machine, keeps_name, language};
    use teigeodata_core::PlaceKind;

    /// Every shipped profile reads, names known components, and keeps only known kinds: a
    /// typo fails here, not in a data build.
    #[test]
    fn every_profile_reads() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut n = 0;
        for entry in std::fs::read_dir(root.join("data/embed")).unwrap() {
            let path = entry.unwrap().path();
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if path.extension().and_then(|e| e.to_str()) != Some("yaml") {
                continue;
            }
            let (_, p) = super::read_profile(&root, name).unwrap();
            super::components(&p.components).unwrap();
            p.world_keep.kinds().unwrap();
            for c in p.countries.values() {
                c.keep.kinds().unwrap();
            }
            n += 1;
        }
        assert!(n >= 8, "{n} profiles");
    }

    /// TG-35: `keep` by kind, a unit's level, a settlement's people and a former unit; a
    /// settlement of unknown size is left out under a minimum; a misspelt kind is refused.
    #[test]
    fn keep_filters_rows() {
        let keep: Keep = serde_saphyr::from_str(
            "{ kinds: [country, admin, settlement], max_level: 3, min_population: 1000000, former: false }",
        )
        .unwrap();
        let kinds = keep.kinds().unwrap();
        let k = |kind, level, people, former| keep.keeps(&kinds, (kind, level, people, former));
        assert!(k(PlaceKind::Country, 0, None, false));
        assert!(k(PlaceKind::Admin, 3, None, false));
        assert!(!k(PlaceKind::Admin, 4, None, false));
        assert!(!k(PlaceKind::Admin, 1, None, true));
        assert!(k(PlaceKind::Settlement, 0, Some(1_000_000), false));
        assert!(!k(PlaceKind::Settlement, 0, Some(999_999), false));
        assert!(!k(PlaceKind::Settlement, 0, None, false));
        assert!(!k(PlaceKind::Locality, 0, Some(5_000_000), false));
        // The default keeps every row, former units too.
        let all = Keep::default();
        assert!(all.all());
        assert!(all.keeps(&[], (PlaceKind::Admin, 9, None, true)));
        let bad: Keep = serde_saphyr::from_str("{ kinds: [city] }").unwrap();
        assert!(bad.kinds().unwrap_err().contains("`city`"));
    }
    use teigeodata_format::names::{NameRecord, Origin, Tag};

    #[test]
    fn machine_names_are_kept_or_dropped_but_never_the_canonical_name() {
        let rec = |origin: Origin| NameRecord {
            text: "पोखरा",
            lang: Tag::new("ne"),
            script: Tag::new("Deva"),
            rule: origin.code(),
            ..NameRecord::default()
        };
        let (person, machine) = (rec(Origin::Official), rec(Origin::Transliteration));
        let ne = [language("ne-Deva").unwrap()];
        for langs in [&ne[..], &[]] {
            assert!(keeps_name(langs, Machine::Keep, 1, &machine));
            assert!(!keeps_name(langs, Machine::Drop, 1, &machine));
            assert!(keeps_name(langs, Machine::Drop, 1, &person));
            assert!(keeps_name(langs, Machine::Drop, 0, &machine), "canonical");
        }
        assert!(!keeps_name(
            &[language("en").unwrap()],
            Machine::Keep,
            1,
            &person
        ));
    }

    #[test]
    fn a_part_without_outlines_keeps_every_other_section() {
        use teigeodata_format::{Encoding, Kind, Pack, Writer};
        let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
        let sections: [(Kind, &[u8]); 3] = [
            (Kind::PLACES, b"places"),
            (Kind::ARCS, b"arcs"),
            (Kind::ADMIN_REGION, b"index"),
        ];
        for (k, b) in sections {
            w.section_bytes(k, Encoding::RAW, 1, b).unwrap();
        }
        let pack = w
            .layout(false)
            .unwrap()
            .assemble(&[b"places", b"arcs", b"index"])
            .unwrap();
        let kinds = |b: &[u8]| -> Vec<Kind> {
            Pack::open_verified(b)
                .unwrap()
                .sections()
                .map(|s| s.kind())
                .collect()
        };
        assert_eq!(
            super::outlined(pack.clone(), super::Outlines::Keep).unwrap(),
            pack
        );
        let cut = super::outlined(pack, super::Outlines::None).unwrap();
        let left = kinds(&cut);
        assert!(left.contains(&Kind::PLACES));
        assert!(!left.contains(&Kind::ARCS) && !left.contains(&Kind::ADMIN_REGION));
        let m = Pack::open_verified(&cut).unwrap();
        assert_eq!(
            (m.manifest().address(), m.manifest().release()),
            ("np", "2026.11.0")
        );
    }

    #[test]
    fn a_layer_keeps_its_parts_redirects_to_its_own_places() {
        use teigeodata_core::PlaceId;
        use teigeodata_format::component::{Component, Components};
        use teigeodata_format::{Encoding, Kind, Pack, Writer, idmap, redirects};
        let id = |n: u64| PlaceId::from_raw(n).unwrap();
        let pack = |ids: &[u64], moved: &[(u64, Option<u64>)]| -> Vec<u8> {
            let ids: Vec<PlaceId> = ids.iter().map(|&n| id(n)).collect();
            let moved: Vec<_> = moved.iter().map(|&(o, n)| (id(o), n.map(id))).collect();
            let bodies = [
                idmap::encode(&ids).unwrap(),
                redirects::encode(&moved).unwrap(),
            ];
            let mut w = Writer::new("np", "places", "2026.11.0").unwrap();
            w.section_bytes(Kind::IDMAP, Encoding::TABLE, ids.len() as u64, &bodies[0])
                .unwrap();
            w.section_bytes(
                Kind::REDIRECTS,
                Encoding::TABLE,
                moved.len() as u64,
                &bodies[1],
            )
            .unwrap();
            let parts: Vec<&[u8]> = bodies.iter().map(Vec::as_slice).collect();
            w.layout(false).unwrap().assemble(&parts).unwrap()
        };
        // 11's survivor is in no part and is left out; 2 is current in the first part, so the
        // second part's redirect of it is not kept; the second part's fate of 10 wins.
        let a = pack(&[1, 2], &[(10, Some(1)), (11, Some(99)), (12, None)]);
        let b = pack(&[3], &[(10, Some(3)), (2, Some(3))]);
        let packs = [
            Pack::open_verified(&a).unwrap(),
            Pack::open_verified(&b).unwrap(),
        ];
        let point = Components::of(&[Component::Point]);
        let (kind, _, n, body) = super::redirects(&packs, point).unwrap().unwrap();
        assert_eq!((kind, n), (Kind::REDIRECTS, 2));
        assert_eq!(
            body,
            redirects::encode(&[(id(10), Some(id(3))), (id(12), None)]).unwrap()
        );
        // A layer without `point`, or parts that retire nothing, carry none.
        assert!(
            super::redirects(&packs, Components::NONE)
                .unwrap()
                .is_none()
        );
        let plain = pack(&[1], &[]);
        let plain = [Pack::open_verified(&plain).unwrap()];
        assert!(super::redirects(&plain, point).unwrap().is_none());
    }

    #[test]
    fn a_layer_with_an_address_needs_its_own_release() {
        let file = |extra: &str| -> super::File {
            serde_saphyr::from_str(&format!(
                "about: x\nbuild: lite\ncomponents: [point]\nwire_kb: 1\n{extra}"
            ))
            .unwrap()
        };
        let named = file("address: app-np\n");
        assert_eq!(
            super::layer_name(&named, Some("2026.11.18")).unwrap(),
            Some(("app-np", "2026.11.18"))
        );
        assert!(
            super::layer_name(&named, None)
                .unwrap_err()
                .contains("--release")
        );
        let plain = file("");
        assert_eq!(super::layer_name(&plain, None).unwrap(), None);
        assert!(super::layer_name(&plain, Some("2026.11.18")).is_err());
    }

    #[test]
    fn a_language_with_its_script_keeps_only_that_script() {
        let rec = |text, lang, script| NameRecord {
            text,
            lang: Tag::new(lang),
            script: Tag::new(script),
            ..NameRecord::default()
        };
        let deva = rec("पोखरा", "ne", "Deva");
        let roman = rec("Pokharā", "ne", "Latn");
        let ne = language("ne-Deva").unwrap();
        assert!(ne.keeps(&deva));
        assert!(
            !ne.keeps(&roman),
            "a romanisation tagged ne is not a Nepali name"
        );
        let any = language("ne").unwrap();
        assert!(any.keeps(&deva) && any.keeps(&roman));
        assert!(!language("en").unwrap().keeps(&deva));
        assert!(language("ne-Deva-x").is_none() && language("ne-De").is_none());
    }
}
