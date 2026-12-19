//! `forge make`: one country's pack from its recipe, every stage keyed by content (ADR-0035,
//! D-095).
//!
//! ```text
//! forge make <cc> --release <version> [--lite] [--key <seed-file>] [--ids <registry> | --fresh-ids] [--split] [--force] [--fetch]
//!
//! Without `--ids`, the build reads its own line's registry in its pack directory
//! (`<cc>-ids-main.tsv`, or `<cc>-ids-lite.tsv` with `--lite`; D-240, D-401), so IDs stay
//! stable from one run to the next, and fails when there is none (D-261: `cargo xtask ids
//! restore` puts the released ones back); `--fresh-ids` numbers a first build on purpose.
//! ```
//!
//! The recipe is `data/countries/<cc>/build.yaml`. The stages are `read` for each points
//! source, `conflate` over them, `buildings` and `core`, `topology`, `dem` (the recipe's DEM
//! tileset over its extent, for place elevations, D-111), then `build`. Each stage's key is
//! a BLAKE3 hash of the stage name, the stage's code, the pinned inputs (their `sources.lock`
//! entries), the configuration (the country profile, the arguments, the ID registry) and the
//! keys of the stages it reads.
//! A stage whose output directory holds a stamp with its key is skipped. A stamp is written
//! only after the stage succeeds, and removed before it starts, so a killed run resumes from
//! the first stage it did not finish. `--force` runs every stage.
//!
//! A stage's code is the hash `build.rs` computes over the modules it reaches and the path
//! dependencies (D-108): a change to the names code reruns `build` only, not the 40–120 s of
//! stages before it.

use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Deserialize;

use crate::budget::{self, Budget, Usage};
use crate::build;
use crate::buildings;
use crate::conflate;
use crate::core;
use crate::dem;
use crate::lock::Lock;
use crate::read;
use crate::topo;

/// Each stage's code version, from `build.rs`.
const CODE_READ: &[u8] = env!("FORGE_CODE_READ").as_bytes();
const CODE_CONFLATE: &[u8] = env!("FORGE_CODE_CONFLATE").as_bytes();
const CODE_BUILDINGS: &[u8] = env!("FORGE_CODE_BUILDINGS").as_bytes();
const CODE_CORE: &[u8] = env!("FORGE_CODE_CORE").as_bytes();
const CODE_TOPOLOGY: &[u8] = env!("FORGE_CODE_TOPOLOGY").as_bytes();
const CODE_DEM: &[u8] = env!("FORGE_CODE_DEM").as_bytes();
const CODE_BUILD: &[u8] = env!("FORGE_CODE_BUILD").as_bytes();

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recipe {
    #[expect(dead_code, reason = "checked by `cargo xtask check-data`")]
    schema: String,
    admin: String,
    /// The timezone sources, in priority order: a build takes the first its licence gate lets
    /// it read (D-138; main timezone-boundary-builder, lite tzdb).
    #[serde(default)]
    timezones: Vec<String>,
    /// The zones that win where a timezone source's zones overlap (D-084): the perspective.
    #[serde(default)]
    timezone_first: Vec<String>,
    points: Vec<Points>,
    #[serde(default)]
    extent: Option<String>,
    #[serde(default)]
    buildings: Vec<Buildings>,
    /// The DEM tilesets place elevations come from (D-111), in priority order: a build takes
    /// the first its licence gate lets it read (D-132).
    #[serde(default)]
    dem: Vec<String>,
    /// The terrain tiers beside the DEM (D-423): factors of its post spacing, finest first.
    #[serde(default)]
    dem_tiers: Vec<u32>,
    /// Whether the DEM is also cut into packs of one 1° cell each (D-425).
    #[serde(default)]
    dem_cells: bool,
    /// The independent ground reference the pack's DEM is gated against (G-ELEV-P90, D-428).
    #[serde(default)]
    elevation_reference: Option<ElevationReference>,
    /// The population grid admin units' modelled population comes from (D-123).
    #[serde(default)]
    population: Option<String>,
    /// The resources one build may use (G-budget).
    #[serde(default)]
    budget: Option<Budget>,
    /// Wire budgets per component (G-wire, D-135).
    #[serde(default)]
    #[expect(dead_code, reason = "checked by `cargo xtask check-pack`")]
    wire_kb: std::collections::BTreeMap<String, u64>,
    /// The country's slice of the embedded baseline (D-145), made after the build.
    #[serde(default)]
    pub(crate) baseline: Option<Baseline>,
    /// A deeper admin level from OpenStreetMap, cut to the boundary source's finest units
    /// (D-363); a build reads it only when its licence gate allows the extract.
    #[serde(default)]
    pub(crate) deepest: Option<topo::deepest::Spec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Baseline {
    cities: String,
    tolerance_m: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Buildings {
    reader: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Points {
    reader: String,
    source: String,
    #[serde(default)]
    extra: Vec<String>,
}

impl Recipe {
    /// The country's `build.yaml`.
    pub(crate) fn read(country: &Path) -> Result<Self, String> {
        let path = country.join("build.yaml");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Every pinned source the recipe names, once each in recipe order, with the postal
    /// sources `postal`: what `--fetch` brings into the store.
    fn inputs<'a>(&'a self, postal: &'a [String]) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::new();
        let points = self
            .points
            .iter()
            .flat_map(|p| std::iter::once(&p.source).chain(&p.extra));
        let all = points
            .chain(std::iter::once(&self.admin))
            .chain(&self.timezones)
            .chain(self.buildings.iter().map(|b| &b.source))
            .chain(&self.dem)
            .chain(&self.population)
            .chain(self.baseline.iter().map(|b| &b.cities))
            .chain(self.deepest.iter().map(|d| &d.source))
            .chain(postal);
        for id in all {
            if !out.contains(&id.as_str()) {
                out.push(id);
            }
        }
        out
    }
}

/// A stage key: BLAKE3 over length-prefixed parts, so no two part lists collide.
fn key(parts: &[&[u8]]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().to_hex().to_string()
}

/// The files a stage owns in `dir` (all but stamps, or those whose name contains `owns`),
/// one line each: BLAKE3, size, name; sorted by name.
fn manifest(dir: &Path, owns: Option<&str>) -> Result<String, String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with(".key") && owns.is_none_or(|o| n.contains(o)))
        .collect();
    names.sort();
    let mut out = String::new();
    // Streamed in fixed chunks: memory stays bounded whatever the output size.
    let mut buf = vec![0_u8; 1 << 20];
    for n in names {
        let path = dir.join(&n);
        let mut h = blake3::Hasher::new();
        let mut f = fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        loop {
            let n = f
                .read(&mut buf)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let Some(chunk) = buf.get(..n).filter(|c| !c.is_empty()) else {
                break;
            };
            h.update(chunk);
        }
        let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
        let _ = writeln!(out, "{} {size} {n}", h.finalize().to_hex());
    }
    Ok(out)
}

/// Runs `run` unless `dir/stamp` holds `key` and the stage's files are as it left them;
/// `Ok(None)` for a hit, else the stage's summary.
fn stage(
    (dir, stamp, owns): (&Path, &str, Option<&str>),
    key: &str,
    force: bool,
    run: impl FnOnce() -> Result<String, String>,
) -> Result<Option<String>, String> {
    let path = dir.join(stamp);
    if !force
        && let Ok(text) = fs::read_to_string(&path)
        && text.lines().next() == Some(key)
        && text.split_once('\n').map(|(_, m)| m) == Some(manifest(dir, owns)?.as_str())
    {
        return Ok(None);
    }
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let summary = run()?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    write_atomic(&path, format!("{key}\n{}", manifest(dir, owns)?).as_bytes())?;
    Ok(Some(summary))
}

/// Writes `bytes` to `path` through `<path>.tmp` and a rename, so a reader or a killed run never
/// sees a partial file at `path`.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The pinned identity of sources: each one's ID, SHA-256 and size.
fn pinned(lock: &Lock, ids: &[&str]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for id in ids {
        let s = lock.get(id)?;
        out.extend_from_slice(format!("{}\t{}\t{}\n", s.id, s.sha256, s.size).as_bytes());
    }
    Ok(out)
}

/// The postal inputs of a build: `postal.yaml`, each codes file it names, and the pinned
/// source each is checked against (D-105). Empty when the country has no postal file.
fn postal_inputs(country: &Path, lock: &Lock) -> Result<Vec<u8>, String> {
    let (yaml, codes) = postal_codes(country)?;
    let mut out = yaml;
    for c in &codes {
        out.extend_from_slice(blake3::hash(&read_or_empty(&country.join(&c.file))?).as_bytes());
        out.extend(pinned(lock, &[c.source.as_str()])?);
    }
    Ok(out)
}

/// One codes file of `postal.yaml` and the pinned source it is checked against.
#[derive(Deserialize)]
struct Codes {
    file: String,
    source: String,
}

/// `postal.yaml`'s bytes and its codes files (both empty when the country has none).
fn postal_codes(country: &Path) -> Result<(Vec<u8>, Vec<Codes>), String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        codes: Vec<Codes>,
    }
    let yaml = read_or_empty(&country.join("postal.yaml"))?;
    if yaml.is_empty() {
        return Ok((yaml, Vec::new()));
    }
    let text = String::from_utf8_lossy(&yaml);
    let file: File = serde_saphyr::from_str(&text).map_err(|e| format!("postal.yaml: {e}"))?;
    Ok((yaml, file.codes))
}

/// The corrections of a build (ADR-0036): every file of `corrections/`, by name, so adding,
/// editing or removing one rebuilds. Empty when the country has none.
fn corrections_inputs(country: &Path) -> Result<Vec<u8>, String> {
    let dir = country.join("corrections");
    let Ok(rd) = fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut files: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    files.sort();
    let mut h = blake3::Hasher::new();
    for f in files {
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned());
        h.update(name.unwrap_or_default().as_bytes());
        h.update(&[0]);
        h.update(&fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?);
        h.update(&[0]);
    }
    Ok(h.finalize().as_bytes().to_vec())
}

/// The naming inputs of a build: the country's lexicon and each romanisation profile its
/// `profile.yaml` lists (names-canonical §5.2).
fn names_inputs(root: &Path, country: &Path) -> Result<Vec<u8>, String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        romanise: Vec<String>,
    }
    let mut out = blake3::hash(&read_or_empty(&country.join("lexicon.yaml"))?)
        .as_bytes()
        .to_vec();
    let text = String::from_utf8_lossy(&read_or_empty(&country.join("profile.yaml"))?).into_owned();
    if text.is_empty() {
        return Ok(out);
    }
    let file: File = serde_saphyr::from_str(&text).map_err(|e| format!("profile.yaml: {e}"))?;
    for id in &file.romanise {
        let p = root.join("data/romanise").join(format!("{id}.yaml"));
        out.extend_from_slice(id.as_bytes());
        out.extend_from_slice(blake3::hash(&read_or_empty(&p)?).as_bytes());
    }
    Ok(out)
}

fn read_or_empty(path: &Path) -> Result<Vec<u8>, String> {
    match fs::read(path) {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Runs stages and keeps the stage table.
struct Runner {
    force: bool,
    log: String,
    ran: usize,
    /// `data/build`, sized after every stage (G-budget).
    out: PathBuf,
    usage: Usage,
}

impl Runner {
    fn step(
        &mut self,
        name: &str,
        at: (&Path, &str, Option<&str>),
        key: &str,
        run: impl FnOnce() -> Result<String, String>,
    ) -> Result<(), String> {
        budget::reset_peak();
        let t = Instant::now();
        let out = stage(at, key, self.force, run)?;
        let short = key.get(..12).unwrap_or(key);
        let Some(summary) = out else {
            let _ = writeln!(self.log, "| {name} | `{short}` | cached | | |");
            return Ok(());
        };
        self.ran += 1;
        let rss = budget::peak_rss();
        self.usage.stage(name, rss);
        self.usage.disk = self.usage.disk.max(budget::tree_bytes(&self.out));
        let mb = rss.map_or_else(|| "–".to_string(), |b| b.div_ceil(1_000_000).to_string());
        let _ = writeln!(
            self.log,
            "| {name} | `{short}` | {} | {:.1} | {mb} |",
            first_line(&summary),
            t.elapsed().as_secs_f64()
        );
        Ok(())
    }

    /// The stage table and the run's line, or the same with the overruns of `budget` (G-budget).
    fn finish(
        mut self,
        root: &Path,
        summary: &Path,
        t: Instant,
        budget: Option<&Budget>,
    ) -> Result<String, String> {
        // Cached stages leave their output too: size the tree once more.
        self.usage.disk = self.usage.disk.max(budget::tree_bytes(&self.out));
        let report = format!(
            "{}\n{} in {:.1?}: {} of the stages ran; {}.",
            self.log,
            summary.strip_prefix(root).unwrap_or(summary).display(),
            t.elapsed(),
            self.ran,
            self.usage.line(),
        );
        let over = budget.map(|b| self.usage.over(b)).unwrap_or_default();
        if over.is_empty() {
            Ok(report)
        } else {
            Err(format!("{report}\n{}", over.join("\n")))
        }
    }
}

/// One `read` stage per points source the build may read (G-lic at schedule time): the
/// sources read and their stage keys, in recipe order.
fn read_stages(
    root: &Path,
    recipe: &Recipe,
    lock: &Lock,
    lite: bool,
    r: &mut Runner,
) -> Result<(Vec<String>, Vec<String>), String> {
    let may_read = |id: &str| -> Result<bool, String> {
        Ok(!lite || build::LITE.contains(&lock.get(id)?.licence_class.as_str()))
    };
    let (mut sources, mut read_keys) = (Vec::new(), Vec::new());
    for p in &recipe.points {
        if !may_read(&p.source)? {
            continue;
        }
        let mut ids: Vec<String> = vec![p.source.clone()];
        for e in &p.extra {
            if may_read(e)? {
                ids.push(e.clone());
            }
        }
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let k = key(&[
            b"read",
            CODE_READ,
            p.reader.as_bytes(),
            &pinned(lock, &id_refs)?,
        ]);
        let dir = root.join("data/build/read").join(&p.source);
        r.step(
            &format!("read {}", p.source),
            (&dir, ".key", None),
            &k,
            || read::run(root, &p.reader, &ids),
        )?;
        sources.push(p.source.clone());
        read_keys.push(k);
    }
    Ok((sources, read_keys))
}

/// The `buildings` stage of every building source the build may read, then `core` over them:
/// the core run's name and key, or `None` when the recipe names no building source (or the
/// build may read none).
fn core_stages(
    root: &Path,
    recipe: &Recipe,
    lock: &Lock,
    ck: &str,
    sources: &[String],
    lite: bool,
    r: &mut Runner,
) -> Result<Option<(String, String)>, String> {
    let (mut names, mut keys) = (Vec::new(), Vec::new());
    for b in &recipe.buildings {
        if lite && !build::LITE.contains(&lock.get(&b.source)?.licence_class.as_str()) {
            continue;
        }
        let extent = recipe
            .extent
            .as_deref()
            .ok_or("buildings need an extent in build.yaml")?;
        let k = key(&[
            b"buildings",
            CODE_BUILDINGS,
            b.reader.as_bytes(),
            &pinned(lock, &[&b.source])?,
            extent.as_bytes(),
        ]);
        let dir = root.join("data/build/buildings").join(&b.source);
        r.step(
            &format!("buildings {}", b.source),
            (&dir, ".key", None),
            &k,
            || buildings::run(root, &b.reader, &b.source, extent),
        )?;
        names.push(b.source.clone());
        keys.push(k);
    }
    if names.is_empty() {
        return Ok(None);
    }
    let (points_run, run) = (sources.join("+"), names.join("+"));
    let k = key(&[b"core", CODE_CORE, ck.as_bytes(), keys.join(",").as_bytes()]);
    let dir = root.join("data/build/core").join(&points_run).join(&run);
    r.step("core", (&dir, ".key", None), &k, || {
        core::run(root, &points_run, &run)
    })?;
    Ok(Some((run, k)))
}

/// The admin source's shared arcs and polygons (B10): the boundary source's own, or with the
/// recipe's deeper level when the build may read it (D-363); the set's name and its key.
fn topology_stage(
    root: &Path,
    recipe: &Recipe,
    lock: &Lock,
    lite: bool,
    r: &mut Runner,
) -> Result<(String, String), String> {
    let admin = recipe.admin.as_str();
    let deepest = match &recipe.deepest {
        Some(d) if first_allowed(std::slice::from_ref(&d.source), lock, lite)?.is_some() => Some(d),
        _ => None,
    };
    let (set, dk) = match deepest {
        Some(d) => {
            let set = topo::deepest::set_name(admin, d);
            let spec = format!(
                "{}\0{}\0{}\0{}",
                d.source, d.osm_admin_level, d.number, d.name
            );
            let dk = key(&[
                b"deepest",
                CODE_TOPOLOGY,
                &pinned(lock, &[admin, d.source.as_str()])?,
                spec.as_bytes(),
            ]);
            let dir = root.join("data/build/deepest").join(&set);
            r.step(&format!("deepest {set}"), (&dir, ".key", None), &dk, || {
                topo::deepest::run(root, admin, d)
            })?;
            (set, dk)
        }
        None => (admin.to_string(), String::new()),
    };
    let k = key(&[
        b"topology",
        CODE_TOPOLOGY,
        &pinned(lock, &[admin])?,
        dk.as_bytes(),
    ]);
    let dir = root.join("data/build/topology").join(&set);
    r.step(&format!("topology {set}"), (&dir, ".key", None), &k, || {
        topo::run(root, &set)
    })?;
    Ok((set, k))
}

/// `forge deepest <cc>`: the recipe's deeper level alone (D-363).
pub(crate) fn deepest(root: &Path, cc: &str) -> Result<String, String> {
    let recipe = Recipe::read(&root.join("data/countries").join(cc))?;
    let d = recipe
        .deepest
        .as_ref()
        .ok_or_else(|| format!("{cc}: build.yaml names no `deepest` level"))?;
    topo::deepest::run(root, &recipe.admin, d)
}

/// The box of whole-degree tiles that covers an extent `west,south,east,north`: the tiles
/// holding its corners, so an edge on a whole degree takes no tile beyond it.
fn tile_box(extent: &str) -> Result<String, String> {
    let v: Vec<f64> = extent
        .split(',')
        .map(|x| x.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .map_err(|e| format!("extent `{extent}`: {e}"))?;
    let &[west, south, east, north] = v.as_slice() else {
        return Err(format!("extent `{extent}`: expected west,south,east,north"));
    };
    #[allow(clippy::cast_possible_truncation, reason = "whole degrees")]
    let deg = |x: f64| x as i32;
    Ok(format!(
        "{},{},{},{}",
        deg(west.floor()),
        deg(south.floor()),
        deg(east.ceil()) - 1,
        deg(north.ceil()) - 1
    ))
}

/// A recipe's ground reference for G-ELEV-P90 (D-428): a tileset of reference heights and the
/// geoid that turns them into the DEM's datum.
#[derive(Deserialize)]
struct ElevationReference {
    source: String,
    geoid: String,
}

/// The build's arguments from the recipe: the admin source, and the timezone source, DEM and
/// population grid when named. The DEM and grid are passed in the lite build too, whose
/// licence gate then reports them as not read.
fn recipe_args(recipe: &Recipe, tz: Option<&str>, dem: Option<&str>) -> Vec<String> {
    let mut out = vec!["--admin".to_string(), recipe.admin.clone()];
    let (tz, dem) = (tz.map(str::to_string), dem.map(str::to_string));
    let first = (!recipe.timezone_first.is_empty()).then(|| recipe.timezone_first.join(","));
    // Tiers only with a DEM to make them from.
    let tiers = (dem.is_some() && !recipe.dem_tiers.is_empty()).then(|| {
        let f: Vec<String> = recipe.dem_tiers.iter().map(u32::to_string).collect();
        f.join(",")
    });
    for (flag, id) in [
        ("--tz", &tz),
        ("--tz-first", &first),
        ("--dem", &dem),
        ("--dem-tiers", &tiers),
        ("--population", &recipe.population),
    ] {
        out.extend(id.iter().flat_map(|d| [flag.to_string(), d.clone()]));
    }
    // Cells only with a DEM to cut.
    if dem.is_some() && recipe.dem_cells {
        out.push("--dem-cells".into());
    }
    out
}

/// The recipe's DEM for this build: the first its licence gate lets it read.
fn dem_of<'a>(recipe: &'a Recipe, lock: &Lock, lite: bool) -> Result<Option<&'a str>, String> {
    first_allowed(&recipe.dem, lock, lite)
}

/// The recipe's timezone source for this build: the first its licence gate lets it read.
fn tz_of<'a>(recipe: &'a Recipe, lock: &Lock, lite: bool) -> Result<Option<&'a str>, String> {
    first_allowed(&recipe.timezones, lock, lite)
}

/// The first of `ids` (a priority list) the build may read.
fn first_allowed<'a>(
    ids: &'a [String],
    lock: &Lock,
    lite: bool,
) -> Result<Option<&'a str>, String> {
    for id in ids {
        if !lite || build::LITE.contains(&lock.get(id)?.licence_class.as_str()) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// The `dem` stage: the recipe's DEM tileset as a DEM section over the tiles of its extent,
/// when the build may read it; its key.
fn dem_stage(
    root: &Path,
    recipe: &Recipe,
    lock: &Lock,
    lite: bool,
    r: &mut Runner,
) -> Result<Option<String>, String> {
    let Some(id) = dem_of(recipe, lock, lite)? else {
        return Ok(None);
    };
    let extent = recipe
        .extent
        .as_deref()
        .ok_or("a DEM needs an extent in build.yaml")?;
    let bx = tile_box(extent)?;
    let mut ids = vec![id];
    ids.extend(dem::section::geoids(lock, id)?);
    let step = dem::section::STEP_MM.to_le_bytes();
    let k = key(&[b"dem", CODE_DEM, &pinned(lock, &ids)?, bx.as_bytes(), &step]);
    let dir = root.join("data/build/dem-section").join(id);
    r.step(&format!("dem {id}"), (&dir, ".key", None), &k, || {
        dem::section::run(root, &[id.to_string(), bx.clone()])
    })?;
    Ok(Some(k))
}

/// `--fetch`: brings every input the build may read into the store (pinned bytes only; the
/// mirror first, D-127), so a fresh machine or CI runner builds from one command.
fn fetch_inputs(
    root: &Path,
    recipe: &Recipe,
    country: &Path,
    lock: &Lock,
    lite: bool,
) -> Result<(), String> {
    let postal: Vec<String> = postal_codes(country)?
        .1
        .into_iter()
        .map(|c| c.source)
        .collect();
    let mut ids = Vec::new();
    for id in recipe.inputs(&postal) {
        if !lite || build::LITE.contains(&lock.get(id)?.licence_class.as_str()) {
            ids.push(id.to_string());
        }
    }
    // The geoids a DEM on another datum is moved with (D-132).
    if let Some(dem) = dem_of(recipe, lock, lite)? {
        for g in dem::section::geoids(lock, dem)? {
            if !ids.iter().any(|i| i == g) {
                ids.push(g.to_string());
            }
        }
    }
    for id in rule_sources(lock, tz_of(recipe, lock, lite)?)? {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    // G-ELEV-P90's reference and geoid: read by the gate only, never into the pack (D-428).
    let has_dem = dem_of(recipe, lock, lite)?.is_some();
    if let Some(e) = recipe.elevation_reference.as_ref().filter(|_| has_dem) {
        for id in [&e.source, &e.geoid] {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
    }
    // What the country's transliteration profiles train on (D-228).
    let cc = country
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    for id in build::official::sources(root, cc)? {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    // The census tables (D-386), through the licence gate as every input.
    for id in build::census::sources(root, cc)? {
        if !ids.contains(&id)
            && (!lite || build::LITE.contains(&lock.get(&id)?.licence_class.as_str()))
        {
            ids.push(id);
        }
    }
    for xlit in build::Profile::read(root, cc)?.transliterate {
        for id in crate::xlit::sources(root, &xlit, lite)? {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    crate::fetch::run(root, &ids, false, false)
}

/// The zone rules' tzdb data and code (D-196): the release of timezone source `tz`.
fn rule_sources(lock: &Lock, tz: Option<&str>) -> Result<Vec<String>, String> {
    Ok(match tz {
        Some(t) => build::tz_rules::sources(lock, t)?.1.into(),
        None => Vec::new(),
    })
}

/// `forge make <cc> …`.
/// The conflate stage over the read stages, configured by the profile; returns its key.
fn conflate_stage(
    root: &Path,
    cc: &str,
    profile: &[u8],
    (sources, read_keys): (&[String], &[String]),
    r: &mut Runner,
) -> Result<String, String> {
    let joined_keys = read_keys.join(",");
    let ck = key(&[
        b"conflate",
        CODE_CONFLATE,
        cc.as_bytes(),
        profile,
        joined_keys.as_bytes(),
    ]);
    let dir = root.join("data/build/conflate").join(sources.join("+"));
    r.step("conflate", (&dir, ".key", None), &ck, || {
        conflate::run(root, cc, sources)
    })?;
    Ok(ck)
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<String, String> {
    let t = Instant::now();
    let (cc, pass) = make_args(args)?;
    let pass = with_registry(root, cc, pass)?;
    let lite = pass.iter().any(|a| a == "--lite");
    let flag = |name: &str| {
        pass.iter()
            .position(|a| a == name)
            .and_then(|i| pass.get(i + 1))
    };
    let country = root.join("data/countries").join(cc);
    let recipe = Recipe::read(&country)?;
    let lock = Lock::read(&root.join("data/sources.lock"))?;
    if args.iter().any(|a| a == "--fetch") {
        fetch_inputs(root, &recipe, &country, &lock, lite)?;
    }
    let profile = fs::read(country.join("profile.yaml")).map_err(|e| e.to_string())?;
    let mut r = Runner {
        force: args.iter().any(|a| a == "--force"),
        log: String::from("| Stage | Key | Run | s | Peak MB |\n|---|---|---|--:|--:|\n"),
        ran: 0,
        out: root.join("data/build"),
        usage: Usage::default(),
    };

    let (sources, read_keys) = read_stages(root, &recipe, &lock, lite, &mut r)?;
    if sources.len() < 2 {
        return Err(format!(
            "{cc}: this build may read {} points source(s); conflation needs two",
            sources.len()
        ));
    }

    let ck = conflate_stage(root, cc, &profile, (&sources, &read_keys), &mut r)?;

    // buildings and core: the consensus points with the settlement core (D-091).
    let core_key = core_stages(root, &recipe, &lock, &ck, &sources, lite, &mut r)?;

    let (set, tk) = topology_stage(root, &recipe, &lock, lite, &mut r)?;
    let dem_key = dem_stage(root, &recipe, &lock, lite, &mut r)?;

    // build: the conflation (and core), the topology, the admin and timezone sources, the
    // postal, naming and ISO 3166 inputs, the arguments, the ID registry and the signing seed.
    let mut build_args: Vec<String> = vec![cc.clone(), "--topology".to_string()];
    build_args.extend(pass.iter().cloned());
    if let Some((run, _)) = &core_key {
        build_args.extend(["--core".to_string(), run.clone()]);
    }
    let tz = tz_of(&recipe, &lock, lite)?;
    build_args.extend(recipe_args(&recipe, tz, dem_of(&recipe, &lock, lite)?));
    if let Some((_, source)) = set.split_once('+') {
        build_args.extend(["--deepest".to_string(), source.to_string()]);
    }
    build_args.extend(sources.iter().cloned());
    let mut inputs: Vec<&str> = vec![recipe.admin.as_str()];
    inputs.extend(set.split_once('+').map(|(_, s)| s));
    inputs.extend(tz);
    let rules = rule_sources(&lock, tz)?;
    inputs.extend(rules.iter().map(String::as_str));
    inputs.extend(recipe.population.iter().map(String::as_str));
    let file = |name: &str| flag(name).map_or(Ok(Vec::new()), |p| read_or_empty(&root.join(p)));
    let bk = key(&[
        b"build",
        CODE_BUILD,
        ck.as_bytes(),
        core_key.as_ref().map_or(&b""[..], |k| k.1.as_bytes()),
        tk.as_bytes(),
        dem_key.as_deref().unwrap_or_default().as_bytes(),
        &pinned(&lock, &inputs)?,
        &profile,
        &postal_inputs(&country, &lock)?,
        &names_inputs(root, &country)?,
        &corrections_inputs(&country)?,
        &split_input(&pass, &country)?,
        &read_or_empty(&country.join("iso3166.yaml"))?,
        build_args.join("\0").as_bytes(),
        &file("--ids")?,
        blake3::hash(&file("--key")?).as_bytes(),
    ]);
    let build_name = if lite { "lite" } else { "main" };
    let dir = root.join("data/build/pack").join(cc);
    // The pack directory holds both builds: each stamp covers only its build's files.
    let stamp = format!(".key-{build_name}");
    let owns = format!("-{build_name}.");
    r.step("build", (&dir, &stamp, Some(&owns)), &bk, || {
        build::run(root, &build_args)
    })?;
    elevation_gate(root, &recipe, (cc, lite), (&lock, &bk), &mut r)?;
    // baseline: the country's slice of the embedded baseline, from the pack just built.
    if let Some(b) = &recipe.baseline {
        let seed = file("--key")?;
        baseline_stage(
            root,
            cc,
            b,
            (lite, flag("--key"), &seed),
            &lock,
            &bk,
            &mut r,
        )?;
    }
    r.finish(
        root,
        &dir.join(format!("summary-{build_name}.md")),
        t,
        recipe.budget.as_ref(),
    )
}

/// G-ELEV-P90 (D-428): the pack just built, its DEM against the recipe's ground reference
/// when the recipe names one and the build has a DEM; cached on the build's key and the
/// reference's pins.
fn elevation_gate(
    root: &Path,
    recipe: &Recipe,
    (cc, lite): (&str, bool),
    (lock, bk): (&Lock, &str),
    r: &mut Runner,
) -> Result<(), String> {
    let has_dem = dem_of(recipe, lock, lite)?.is_some();
    let Some(e) = recipe.elevation_reference.as_ref().filter(|_| has_dem) else {
        return Ok(());
    };
    let build_name = if lite { "lite" } else { "main" };
    let pack = root
        .join("data/build/pack")
        .join(cc)
        .join(format!("{cc}-places-{build_name}.tgd"));
    let gk = key(&[
        b"elevation-gate",
        CODE_BUILD,
        bk.as_bytes(),
        &pinned(lock, &[e.source.as_str(), e.geoid.as_str()])?,
    ]);
    let at = root
        .join("data/build/dem-ref")
        .join(format!("{cc}-{build_name}"));
    r.step("elevation-gate", (&at, ".key", None), &gk, || {
        dem::reference::gate_pack(root, &pack, &e.source, &e.geoid)
    })
}

/// The split a `--split` build follows (D-191): part of the build stage's key.
fn split_input(pass: &[String], country: &Path) -> Result<Vec<u8>, String> {
    if pass.iter().any(|a| a == "--split") {
        read_or_empty(&country.join("split.yaml"))
    } else {
        Ok(Vec::new())
    }
}

/// The country code and the arguments `make` passes on to `build` (all but `--force` and
/// `--fetch`); `--release` is required.
/// `pass` with `--ids` naming this build's own ID registry (`<cc>-ids-lite.tsv` with `--lite`,
/// else `<cc>-ids-main.tsv`) when none is named (D-240): a build without the last registry
/// numbers every place afresh, and a place left out then shifts every later ID. Lite and main
/// are two ID lines (D-368), so one never starts from the other's registry, however new it is
/// (D-401). `--fresh-ids` asks for a first build; with neither and no registry, the build is
/// refused (D-261), never numbered afresh unasked.
fn with_registry(root: &Path, cc: &str, mut pass: Vec<String>) -> Result<Vec<String>, String> {
    if let Some(i) = pass.iter().position(|a| a == "--fresh-ids") {
        pass.remove(i);
        return Ok(pass);
    }
    if pass.iter().any(|a| a == "--ids") {
        return Ok(pass);
    }
    let build = if pass.iter().any(|a| a == "--lite") {
        "lite"
    } else {
        "main"
    };
    let p = format!("data/build/pack/{cc}/{cc}-ids-{build}.tsv");
    if !root.join(&p).is_file() {
        return Err(format!(
            "{cc}: no {build} ID registry at {p}: run `cargo xtask ids restore --build {build}`, \
             name one with --ids, or pass --fresh-ids for a first build (D-261)"
        ));
    }
    pass.extend(["--ids".to_string(), p]);
    Ok(pass)
}

fn make_args(args: &[String]) -> Result<(&String, Vec<String>), String> {
    let usage = "usage: forge make <cc> --release <version> [--lite] [--key <seed-file>] [--ids <registry> | --fresh-ids] [--split] [--force] [--fetch]";
    let cc = args.first().ok_or(usage)?;
    let pass: Vec<String> = args
        .iter()
        .skip(1)
        .filter(|a| *a != "--force" && *a != "--fetch")
        .cloned()
        .collect();
    if !pass.iter().any(|a| a == "--release") {
        return Err(usage.into());
    }
    Ok((cc, pass))
}

/// The baseline stage (D-145): the country's slice of the embedded baseline, keyed on the
/// build's key `bk`, the pinned city list, the arguments and the signing seed.
fn baseline_stage(
    root: &Path,
    cc: &str,
    b: &Baseline,
    (lite, key_file, seed): (bool, Option<&String>, &[u8]),
    lock: &Lock,
    bk: &str,
    r: &mut Runner,
) -> Result<(), String> {
    let mut args = vec![
        cc.to_string(),
        "--tolerance-m".to_string(),
        b.tolerance_m.to_string(),
        "--cities".to_string(),
        b.cities.clone(),
    ];
    if lite {
        args.push("--lite".into());
    }
    if let Some(k) = key_file {
        args.extend(["--key".to_string(), k.clone()]);
    }
    let sk = key(&[
        b"baseline",
        CODE_BUILD,
        bk.as_bytes(),
        &pinned(lock, &[b.cities.as_str()])?,
        args.join("\0").as_bytes(),
        blake3::hash(seed).as_bytes(),
    ]);
    let build_name = if lite { "lite" } else { "main" };
    let dir = root.join("data/build/baseline").join(cc);
    let (stamp, owns) = (format!(".key-{build_name}"), format!("-{build_name}."));
    r.step("baseline", (&dir, &stamp, Some(&owns)), &sk, || {
        build::baseline::run(root, &args)
    })
}

/// The first line of a stage summary, for the stage table.
fn first_line(s: &str) -> String {
    let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("ran");
    line.trim_start_matches('#').trim().replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::{Recipe, key, stage, tile_box, with_registry};
    use std::cell::Cell;
    use std::fs;

    /// D-240, D-401: without `--ids`, the build's own line's registry is the input, never the
    /// other line's however new; a named one and `--fresh-ids` win; no registry is refused (D-261).
    #[test]
    fn make_reads_its_own_lines_registry_unless_told() {
        let root = std::env::temp_dir().join(format!("tgd-make-ids-{}", std::process::id()));
        let dir = root.join("data/build/pack/zz");
        fs::create_dir_all(&dir).unwrap();
        let args = |a: &[&str]| a.iter().map(ToString::to_string).collect::<Vec<_>>();
        let base = args(&["--release", "1", "--lite"]);
        let none = with_registry(&root, "zz", base.clone()).unwrap_err();
        assert!(none.contains("--fresh-ids"), "{none}");
        fs::write(dir.join("zz-ids-main.tsv"), "").unwrap();
        let other = with_registry(&root, "zz", base.clone()).unwrap_err();
        assert!(other.contains("no lite ID registry"), "{other}");
        fs::write(dir.join("zz-ids-lite.tsv"), "").unwrap();
        let got = with_registry(&root, "zz", base.clone()).unwrap();
        assert_eq!(
            got.get(3..),
            Some(&args(&["--ids", "data/build/pack/zz/zz-ids-lite.tsv"])[..])
        );
        // Main reads main's even when lite's is newer (the bug: the newest of either).
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(dir.join("zz-ids-lite.tsv"), "").unwrap();
        let main = with_registry(&root, "zz", args(&["--release", "1"])).unwrap();
        assert_eq!(
            main.get(2..),
            Some(&args(&["--ids", "data/build/pack/zz/zz-ids-main.tsv"])[..])
        );
        let named = args(&["--release", "1", "--ids", "mine.tsv"]);
        assert_eq!(with_registry(&root, "zz", named.clone()).unwrap(), named);
        let fresh = with_registry(&root, "zz", args(&["--release", "1", "--fresh-ids"])).unwrap();
        assert_eq!(fresh, args(&["--release", "1"]));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_recipe_names_every_input_once() {
        let yaml = "schema: teigeodata/build/v1\nadmin: bounds\ntimezones: [tz, tz2]\ntimezone_first: [Asia/Kathmandu]\npoints:\n  - { reader: osm, source: osm }\n  - { reader: geonames, source: gn, extra: [gn-alt, gn-hier] }\nbuildings:\n  - { reader: osm, source: osm }\n  - { reader: msbuildings, source: ms }\ndem: [dem, dem2]\npopulation: pop\nbaseline: { cities: cities, tolerance_m: 500 }\n";
        let recipe: Recipe = serde_saphyr::from_str(yaml).unwrap();
        let postal = ["gpo".to_string(), "bounds".to_string()];
        assert_eq!(
            recipe.inputs(&postal),
            [
                "osm", "gn", "gn-alt", "gn-hier", "bounds", "tz", "tz2", "ms", "dem", "dem2",
                "pop", "cities", "gpo"
            ]
        );
        let bare: Recipe = serde_saphyr::from_str(
            "schema: teigeodata/build/v1\nadmin: bounds\npoints:\n  - { reader: osm, source: osm }\n",
        )
        .unwrap();
        assert_eq!(bare.inputs(&[]), ["osm", "bounds"]);
    }

    #[test]
    fn a_dem_box_takes_the_tiles_of_the_extent_corners() {
        assert_eq!(tile_box("80.0,26.3,88.25,30.5"), Ok("80,26,88,30".into()));
        assert_eq!(tile_box("80,26,88,30"), Ok("80,26,87,29".into()));
        assert_eq!(tile_box("-1.5,-0.5,0.5,1"), Ok("-2,-1,0,0".into()));
        assert!(tile_box("80,26,88").is_err());
    }

    #[test]
    fn stages_skip_on_their_key_and_resume_after_a_failure() {
        let dir = std::env::temp_dir().join(format!("forge-make-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = (dir.as_path(), ".key", None);
        let runs = Cell::new(0);
        let ok = || {
            runs.set(runs.get() + 1);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            fs::write(dir.join("out.parquet"), b"rows").map_err(|e| e.to_string())?;
            Ok("done".to_string())
        };
        let ran = Ok(Some("done".to_string()));
        assert_eq!(stage(at, "a", false, ok), ran);
        assert_eq!(stage(at, "a", false, ok), Ok(None), "a hit");
        assert_eq!(stage(at, "a", true, ok), ran, "forced");
        assert_eq!(stage(at, "b", false, ok), ran, "a new key");
        assert_eq!(runs.get(), 3);
        // An output changed behind the stage's back: it runs again.
        fs::write(dir.join("out.parquet"), b"rowz").expect("write");
        assert_eq!(stage(at, "b", false, ok), ran, "a changed output");
        // A file the stage does not own does not count.
        fs::write(dir.join("np-places-lite.tgd"), b"x").expect("write");
        let main = (dir.as_path(), ".key-main", Some("-main."));
        assert_eq!(stage(main, "m", false, ok), ran);
        fs::write(dir.join("np-places-lite.tgd"), b"y").expect("write");
        assert_eq!(
            stage(main, "m", false, ok),
            Ok(None),
            "another build's file"
        );
        assert_eq!(runs.get(), 5);
        // A failed run leaves no stamp, so the next run with the old key reruns too.
        assert!(stage(at, "c", false, || Err("killed".into())).is_err());
        assert!(!dir.join(".key").exists());
        assert_eq!(stage(at, "b", false, ok), ran);
        assert_eq!(runs.get(), 6);
        let _ = fs::remove_dir_all(&dir);
        // Parts are length-prefixed: moving a byte between parts changes the key.
        assert_ne!(key(&[b"ab", b"c"]), key(&[b"a", b"bc"]));
        assert_eq!(key(&[b"ab", b"c"]), key(&[b"ab", b"c"]));
    }
}
