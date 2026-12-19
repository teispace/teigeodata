//! `check-data`: validates every country folder under `data/countries/<cc>/`.
//!
//! Countries are data, not code (principle P16). Each folder holds:
//!
//! - `profile.yaml` (required, schema `teigeodata/profile/v1`): languages, scripts, the admin
//!   ladder, unit types with their abbreviations and source codes, droppable suffixes, and how
//!   each source encodes unit types; the country's common name per language with a source
//!   (`common_names`, checked on every pack by `check-pack`'s G-name, D-408).
//! - `lexicon.yaml` (optional, schema `teigeodata/lexicon/v1`): generic place-name terms
//!   ([`crate::lexicon`]).
//! - `build.yaml` (optional, schema `teigeodata/build/v1`): how `forge make` builds the
//!   country's packs ([`crate::recipe`]).
//! - `corrections/<id>.yaml` (optional, schema `teigeodata/correction/v1`): reviewed, guarded
//!   corrections ([`crate::corrections`], ADR-0036).
//! - `golden-curated.yaml` (optional) and the generated `tests/golden/<cc>.yaml`: golden search
//!   queries ([`crate::golden`]).
//!
//! The same checks run for every country, so adding one is adding a folder. The source lock,
//! `data/sources.lock`, is checked here too ([`crate::sources`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::Deserialize;
use unicode_script::Script;

use crate::corrections;
use crate::golden;
use crate::iso3166;
use crate::lexicon::{self, Evidence, EvidenceKind, Native, Status};
use crate::postal;
use crate::recipe;
use crate::romanise;
use crate::sources;
use crate::split;
use crate::xlit;

const PROFILE_SCHEMA: &str = "teigeodata/profile/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    schema: String,
    pub(crate) country: String,
    /// ISO 3166-1 alpha-3 (some sources, such as COD-AB, key by it).
    iso3: String,
    pub(crate) name: String,
    /// The country's Wikidata item (`Q837`), for per-country source queries.
    #[serde(default)]
    wikidata: Option<String>,
    /// The phonetic key its names use, by algorithm name (`teigeodata_names::PhoneticKey`).
    #[serde(default)]
    phonetic_key: Option<String>,
    /// BCP 47 language codes, official ones first.
    pub(crate) languages: Vec<String>,
    /// ISO 15924 scripts in use.
    pub(crate) scripts: Vec<String>,
    /// Romanisation profiles (`data/romanise/<id>.yaml`) for its names, in order.
    #[serde(default)]
    pub(crate) romanise: Vec<String>,
    /// Transliteration profiles (`data/xlit/<id>.yaml`) that fill missing names (D-228).
    #[serde(default)]
    pub(crate) transliterate: Vec<String>,
    pub(crate) admin_levels: Vec<AdminLevel>,
    #[serde(default)]
    unit_types: Vec<UnitType>,
    /// Unit types the country no longer has (Nepal's zones): a record named as one never
    /// links to a current unit, and stays a former unit of its own (D-421).
    #[serde(default)]
    former_unit_types: Vec<FormerUnitType>,
    #[serde(default)]
    droppable_suffixes: Vec<Term>,
    /// Spelling conventions of its names in Latin script (D-233).
    #[serde(default)]
    latin_spellings: Vec<Spelling>,
    /// Related languages whose labels fill missing names, per target (D-236).
    #[serde(default)]
    name_donors: Vec<NameDonors>,
    /// The country's common name in its languages, which `name_in` must answer for its
    /// country row in every pack (`cargo xtask check-pack`, TG-37, D-408).
    #[serde(default)]
    pub(crate) common_names: Vec<CommonName>,
    /// Source adapter ID → how that source encodes things for this country.
    #[serde(default)]
    sources: BTreeMap<String, SourceRules>,
    /// Conflation settings: the G-conf recall floor (D-131).
    #[serde(default)]
    conflation: Option<Conflation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Conflation {
    #[serde(default)]
    min_recall: Option<f64>,
}

/// A country's common name in one language, with its source.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommonName {
    /// A BCP 47 language, or language and script (`ne-Deva`).
    pub(crate) lang: String,
    pub(crate) text: String,
    pub(crate) source: String,
}

/// The common names of the country whose folder is `address`, empty without a profile or
/// without any.
pub(crate) fn common_names(root: &Path, address: &str) -> Result<Vec<CommonName>, String> {
    let path = root
        .join("data/countries")
        .join(address)
        .join("profile.yaml");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let p: Profile =
        serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(p.common_names)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdminLevel {
    pub(crate) level: u8,
    pub(crate) english: String,
    #[serde(default)]
    pub(crate) native: Vec<Native>,
}

/// A unit type the country no longer has, with the evidence that it was abolished.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormerUnitType {
    english: String,
    /// The level the type had, required with `source_classes` (D-427).
    #[serde(default)]
    level: u8,
    #[serde(default)]
    native: Vec<Native>,
    /// The classes point sources give units of this type (`A.ADM4H`), D-427.
    #[serde(default)]
    source_classes: Vec<String>,
    evidence: Vec<Evidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitType {
    id: String,
    level: u8,
    english: String,
    #[serde(default)]
    native: Vec<Native>,
    /// The number of units expected (checked against the data build).
    #[serde(default)]
    expected_count: Option<u32>,
    #[serde(default)]
    abbreviations: Vec<Term>,
    /// Source adapter ID → the code that source uses for this unit type.
    #[serde(default)]
    source_codes: BTreeMap<String, String>,
    /// The classes point sources give units of this type (`Q29467088`), D-427.
    #[serde(default)]
    source_classes: Vec<String>,
}

/// A short text with a review status and evidence (abbreviations, droppable suffixes).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Term {
    text: String,
    status: Status,
    #[serde(default)]
    evidence: Vec<Evidence>,
}

/// A spelling convention: a query may write `text` where the names write `means` (`v` for `b`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spelling {
    text: String,
    means: String,
    status: Status,
    #[serde(default)]
    evidence: Vec<Evidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameDonors {
    to: String,
    script: String,
    from: Vec<String>,
    #[serde(default)]
    strip: Vec<String>,
    #[serde(default)]
    word_ends: Vec<WordEnd>,
    status: Status,
    #[serde(default)]
    evidence: Vec<Evidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WordEnd {
    text: String,
    means: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceRules {
    /// Where the unit-type code sits in a source field (for example a P-code digit).
    #[serde(default)]
    unit_type_code: Option<CodeSlice>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CodeSlice {
    field: String,
    offset: usize,
    length: usize,
}

/// Checks every country folder.
pub(crate) fn check(root: &Path) -> Result<String, Vec<String>> {
    let dir = root.join("data/countries");
    let mut countries: Vec<_> = match fs::read_dir(&dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect(),
        Err(e) => return Err(vec![format!("{}: {e}", dir.display())]),
    };
    countries.sort();
    let mut problems = Vec::new();
    let mut terms = 0usize;
    let mut queries = 0usize;
    let mut postal_codes = 0usize;
    let mut fixes = 0usize;
    let mut split_units = 0usize;
    let mut iso_units = 0usize;
    let mut scheme_ids = BTreeSet::new();
    let mut lexicons = Vec::new();
    let known = (romanise::ids(root), xlit_ids(root));
    let lock_text = fs::read_to_string(root.join("data/sources.lock")).unwrap_or_default();
    let pinned = sources::ids(&lock_text);
    for path in &countries {
        let cc = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let at = format!("data/countries/{cc}");
        if cc.len() != 2 || !cc.bytes().all(|b| b.is_ascii_lowercase()) {
            problems.push(format!(
                "{at}: folder must be a lower-case ISO 3166-1 alpha-2 code"
            ));
            continue;
        }
        match fs::read_to_string(path.join("profile.yaml")) {
            Ok(text) => problems.extend(
                check_profile(cc, &text, (&known.0, &known.1))
                    .into_iter()
                    .map(|p| format!("{at}/profile.yaml: {p}")),
            ),
            Err(e) => problems.push(format!("{at}/profile.yaml: {e}")),
        }
        if let Ok(text) = fs::read_to_string(path.join("build.yaml")) {
            problems.extend(
                recipe::check_text(&text, &pinned)
                    .into_iter()
                    .map(|p| format!("{at}/build.yaml: {p}")),
            );
        }
        queries += check_golden(root, path, cc, &mut problems);
        let (n, found) = corrections::check(path);
        fixes += n;
        problems.extend(found.into_iter().map(|p| format!("{at}/{p}")));
        if let Ok(text) = fs::read_to_string(path.join("postal.yaml")) {
            let (n, found) = postal::check(path, &text, &pinned, &mut scheme_ids);
            postal_codes += n;
            problems.extend(found.into_iter().map(|p| format!("{at}/postal.yaml: {p}")));
        }
        let (iso, split) = iso_and_split(path, cc, &mut problems);
        iso_units += iso;
        split_units += split;
        let lex = path.join("lexicon.yaml");
        if lex.exists() {
            match fs::read_to_string(&lex) {
                Ok(text) => {
                    let (n, found) = lexicon::check_text(cc, &text);
                    terms += n;
                    problems.extend(found.into_iter().map(|p| format!("{at}/lexicon.yaml: {p}")));
                    lexicons.push((cc.to_string(), text));
                }
                Err(e) => problems.push(format!("{at}/lexicon.yaml: {e}")),
            }
        }
    }
    let (profiles, found) = romanise::check(root, &lexicons);
    problems.extend(found);
    let (xlits, found) = xlit::check(root, &lexicons);
    problems.extend(found);
    let folders: BTreeSet<String> = countries
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .collect();
    let lock = root.join("data/sources.lock");
    let mut pinned = 0usize;
    match fs::read_to_string(&lock) {
        Ok(text) => {
            let (n, found) = sources::check_text(&text, root, &folders);
            pinned = n;
            problems.extend(found.into_iter().map(|p| format!("data/sources.lock: {p}")));
        }
        Err(e) => problems.push(format!("data/sources.lock: {e}")),
    }
    if problems.is_empty() {
        Ok(format!(
            "data ok: {} countries, {terms} lexicon terms, {queries} golden query entries, {postal_codes} postal codes, {fixes} corrections, {split_units} split units, {iso_units} ISO-coded units, {profiles} romanisation profiles, {xlits} transliteration profiles, {pinned} pinned sources checked",
            countries.len()
        ))
    } else {
        Err(problems)
    }
}

/// Checks country `cc`'s golden query files (its curated file and `tests/golden/<cc>.yaml`);
/// returns the number of query entries.
fn check_golden(root: &Path, path: &Path, cc: &str, problems: &mut Vec<String>) -> usize {
    let mut queries = 0usize;
    for file in [
        path.join("golden-curated.yaml"),
        root.join(format!("tests/golden/{cc}.yaml")),
    ] {
        if let Ok(text) = fs::read_to_string(&file) {
            let shown = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .display()
                .to_string();
            let (counts, found) = golden::check_text(cc, &text);
            queries += counts.values().sum::<usize>();
            problems.extend(found.into_iter().map(|p| format!("{shown}: {p}")));
        }
    }
    queries
}

/// Validates one profile; `cc` is the folder name.
/// `profiles` are the IDs of `data/romanise/*.yaml`.
/// `iso3166.yaml` and `split.yaml` of the country folder `path` (D-197, D-191): their numbers
/// of units, their problems added to `problems`.
fn iso_and_split(path: &Path, cc: &str, problems: &mut Vec<String>) -> (usize, usize) {
    let at = format!("data/countries/{cc}");
    let iso = path.join("iso3166.yaml");
    let mut units = (0, 0);
    if let Ok(text) = fs::read_to_string(&iso) {
        let (n, found) = iso3166::check_text(cc, &text);
        units.0 = n;
        problems.extend(found.into_iter().map(|p| format!("{at}/iso3166.yaml: {p}")));
    }
    if let Ok(text) = fs::read_to_string(path.join("split.yaml")) {
        let (n, found) = split::check_text(&text, iso.exists());
        units.1 = n;
        problems.extend(found.into_iter().map(|p| format!("{at}/split.yaml: {p}")));
    }
    units
}

/// The IDs of `data/xlit/<id>.yaml`, gate files left out.
fn xlit_ids(root: &Path) -> BTreeSet<String> {
    fs::read_dir(root.join("data/xlit"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.ends_with(".gate.yaml"))
        .filter_map(|n| n.strip_suffix(".yaml").map(str::to_owned))
        .collect()
}

/// Each transliteration profile exists; each common name is in one of the country's
/// languages, with a text and a source.
fn check_common_names(p: &Profile, xlits: &BTreeSet<String>) -> Vec<String> {
    let unknown = p.transliterate.iter().filter(|id| !xlits.contains(*id));
    let mut out: Vec<String> = unknown
        .map(|id| format!("transliterate: no profile data/xlit/{id}.yaml"))
        .collect();
    for c in &p.common_names {
        let lang = c.lang.split('-').next().unwrap_or_default();
        if !p.languages.iter().any(|l| l == lang) {
            out.push(format!(
                "common_names: {} is not one of the country's languages",
                c.lang
            ));
        }
        if c.text.trim().is_empty() || c.source.trim().is_empty() {
            out.push(format!(
                "common_names: {} needs a text and a source",
                c.lang
            ));
        }
    }
    out
}

fn check_profile(
    cc: &str,
    text: &str,
    (profiles, xlits): (&BTreeSet<String>, &BTreeSet<String>),
) -> Vec<String> {
    let p: Profile = match serde_saphyr::from_str(text) {
        Ok(p) => p,
        Err(e) => return vec![format!("not a valid profile: {e}")],
    };
    let mut out = Vec::new();
    if p.schema != PROFILE_SCHEMA {
        out.push(format!(
            "schema is `{}`, expected `{PROFILE_SCHEMA}`",
            p.schema
        ));
    }
    for id in &p.romanise {
        if !profiles.contains(id) {
            out.push(format!("romanise: no profile data/romanise/{id}.yaml"));
        } else if !id
            .rsplit('-')
            .next()
            .is_some_and(|sc| p.scripts.iter().any(|x| x == sc))
        {
            out.push(format!(
                "romanise: {id} is for a script the country does not list"
            ));
        }
    }
    out.extend(check_common_names(&p, xlits));
    if p.country != cc.to_ascii_uppercase() {
        out.push(format!(
            "country `{}` must be `{}`",
            p.country,
            cc.to_ascii_uppercase()
        ));
    }
    if p.iso3.len() != 3 || !p.iso3.bytes().all(|b| b.is_ascii_uppercase()) {
        out.push(format!(
            "iso3 `{}` must be three upper-case letters",
            p.iso3
        ));
    }
    if p.name.trim().is_empty() {
        out.push("name is empty".to_string());
    }
    if let Some(q) = &p.wikidata
        && !(q.len() > 1
            && q.starts_with('Q')
            && q[1..].bytes().all(|b| b.is_ascii_digit())
            && !q[1..].starts_with('0'))
    {
        out.push(format!("wikidata `{q}` is not a Wikidata item ID (Q…)"));
    }
    if let Some(r) = p.conflation.as_ref().and_then(|c| c.min_recall)
        && !(r > 0.0 && r <= 1.0)
    {
        out.push(format!("conflation.min_recall {r} is not in (0, 1]"));
    }
    if let Some(k) = &p.phonetic_key
        && teigeodata_names::PhoneticKey::from_name(k).is_none()
    {
        let known: Vec<&str> = teigeodata_names::PhoneticKey::ALL
            .iter()
            .map(|(n, _)| *n)
            .collect();
        out.push(format!("phonetic_key `{k}` is not one of {known:?}"));
    }
    if p.languages.is_empty() {
        out.push("languages is empty".to_string());
    }
    for l in &p.languages {
        if !is_language(l) {
            out.push(format!("`{l}` is not a BCP 47 language code"));
        }
    }
    for s in &p.scripts {
        if Script::from_short_name(s).is_none() {
            out.push(format!("`{s}` is not an ISO 15924 script code"));
        }
    }
    // The admin ladder: levels 1, 2, 3, … without gaps.
    for (i, l) in p.admin_levels.iter().enumerate() {
        if usize::from(l.level) != i + 1 {
            out.push(format!(
                "admin level {} is out of order (expected {})",
                l.level,
                i + 1
            ));
        }
        if l.english.trim().is_empty() {
            out.push(format!("admin level {} has no English name", l.level));
        }
        for n in &l.native {
            native(&format!("admin level {}", l.level), n, &p.scripts, &mut out);
        }
    }
    check_unit_types(&p, &mut out);
    check_former_types(&p, &mut out);
    check_sources(&p, &mut out);
    for s in &p.droppable_suffixes {
        term(&format!("droppable suffix `{}`", s.text), s, &mut out);
    }
    check_spellings(&p.latin_spellings, &mut out);
    check_donors(&p, &mut out);
    out
}

/// Each former unit type (D-421): an English name, native names in the profile's scripts, and
/// evidence that it was abolished.
fn check_former_types(p: &Profile, out: &mut Vec<String>) {
    for f in &p.former_unit_types {
        let at = format!("former unit type `{}`", f.english);
        if f.english.trim().is_empty() {
            out.push("a former unit type has no English name".into());
        }
        if f.evidence.is_empty() {
            out.push(format!("{at}: no evidence that it was abolished"));
        }
        for n in &f.native {
            native(&at, n, &p.scripts, out);
        }
        if !f.source_classes.is_empty() && f.level == 0 {
            out.push(format!("{at}: source_classes need the level the type had"));
        }
        for c in &f.source_classes {
            if c.trim().is_empty() || c.contains('|') {
                out.push(format!("{at}: source class `{c}` must be one class"));
            }
            if p.unit_types.iter().any(|u| u.source_classes.contains(c)) {
                out.push(format!("{at}: `{c}` is also a current unit type's class"));
            }
        }
    }
}

/// Each donor rule: a target among the profile's languages and scripts, and distinct donor
/// languages (ISO 639 codes) other than the target, reviewed.
fn check_donors(p: &Profile, out: &mut Vec<String>) {
    for d in &p.name_donors {
        let at = format!("name donors of `{}` in {}", d.to, d.script);
        if !p.languages.contains(&d.to) || !p.scripts.contains(&d.script) {
            out.push(format!(
                "{at}: the target must be one of the profile's languages and scripts"
            ));
        }
        let code =
            |l: &str| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase());
        let distinct: BTreeSet<&str> = d.from.iter().map(String::as_str).collect();
        if d.from.is_empty()
            || distinct.len() != d.from.len()
            || d.from.iter().any(|l| !code(l) || *l == d.to)
        {
            out.push(format!(
                "{at}: donors must be distinct ISO 639 codes other than the target"
            ));
        }
        if d.word_ends
            .iter()
            .any(|e| e.text.is_empty() || e.text == e.means || e.text.contains(' '))
        {
            out.push(format!(
                "{at}: a word end and its respelling must differ and hold no space"
            ));
        }
        if d.strip.iter().any(|w| w.trim().is_empty() || w.trim() != w) {
            out.push(format!(
                "{at}: type words to strip must be trimmed and not empty"
            ));
        }
        reviewed(&at, d.status, &d.evidence, out);
    }
}

/// Each spelling convention: two different runs of lower-case Latin letters, reviewed.
fn check_spellings(spellings: &[Spelling], out: &mut Vec<String>) {
    for s in spellings {
        let at = format!("latin spelling `{}` for `{}`", s.text, s.means);
        let letters = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_lowercase());
        if !letters(&s.text) || !letters(&s.means) || s.text == s.means {
            out.push(format!(
                "{at}: two different runs of lower-case Latin letters"
            ));
        }
        reviewed(&at, s.status, &s.evidence, out);
    }
}

fn check_unit_types(p: &Profile, out: &mut Vec<String>) {
    let levels: BTreeSet<u8> = p.admin_levels.iter().map(|l| l.level).collect();
    let mut ids = BTreeSet::new();
    for u in &p.unit_types {
        let at = format!("unit type `{}`", u.id);
        if !ids.insert(u.id.as_str()) {
            out.push(format!("{at}: duplicate id"));
        }
        if u.id.is_empty()
            || !u
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
        {
            out.push(format!("{at}: id must be lower_snake_case"));
        }
        if !levels.contains(&u.level) {
            out.push(format!("{at}: level {} is not in admin_levels", u.level));
        }
        if u.english.trim().is_empty() {
            out.push(format!("{at}: no English name"));
        }
        if u.expected_count == Some(0) {
            out.push(format!("{at}: expected_count 0; omit it instead"));
        }
        for n in &u.native {
            native(&at, n, &p.scripts, out);
        }
        for a in &u.abbreviations {
            term(&format!("{at} abbreviation `{}`", a.text), a, out);
        }
        for src in u.source_codes.keys() {
            if !p.sources.contains_key(src) {
                out.push(format!("{at}: source `{src}` is not declared in `sources`"));
            }
        }
    }
}

fn check_sources(p: &Profile, out: &mut Vec<String>) {
    // Every source that encodes unit types must give each unit type a distinct code.
    for (src, rules) in &p.sources {
        if let Some(slice) = &rules.unit_type_code {
            if slice.field.trim().is_empty() || slice.length == 0 {
                out.push(format!(
                    "source `{src}`: unit_type_code needs a field and a length"
                ));
            }
            let mut codes = BTreeMap::new();
            for u in &p.unit_types {
                match u.source_codes.get(src) {
                    Some(code) if code.chars().count() != slice.length => out.push(format!(
                        "unit type `{}`: `{src}` code `{code}` must have length {}",
                        u.id, slice.length
                    )),
                    Some(code) => {
                        if let Some(other) = codes.insert(code.clone(), u.id.clone()) {
                            out.push(format!(
                                "source `{src}`: code `{code}` is used by `{other}` and `{}`",
                                u.id
                            ));
                        }
                    }
                    None => {}
                }
            }
            if slice.offset > 64 {
                out.push(format!(
                    "source `{src}`: unit_type_code offset {} is implausible",
                    slice.offset
                ));
            }
        }
    }
}

fn native(at: &str, n: &Native, scripts: &[String], out: &mut Vec<String>) {
    lexicon::check_native(at, n, out);
    if !scripts.contains(&n.script) {
        out.push(format!(
            "{at}: script `{}` is not in the profile's scripts",
            n.script
        ));
    }
}

fn term(at: &str, t: &Term, out: &mut Vec<String>) {
    if t.text.trim().is_empty() || t.text.trim() != t.text {
        out.push(format!("{at}: empty or padded text"));
    }
    reviewed(at, t.status, &t.evidence, out);
}

/// An entry's review: accepted ones carry evidence, each with detail; a maintainer's is dated.
fn reviewed(at: &str, status: Status, evidence: &[Evidence], out: &mut Vec<String>) {
    if status == Status::Accepted && evidence.is_empty() {
        out.push(format!("{at}: accepted entries need evidence"));
    }
    for e in evidence {
        if e.detail.trim().is_empty() {
            out.push(format!("{at}: evidence without detail"));
        }
        if matches!(e.kind, EvidenceKind::Maintainer) && !lexicon::has_date(&e.detail) {
            out.push(format!("{at}: a maintainer ruling must carry its date"));
        }
    }
}

/// A primary language subtag (ISO 639, 2–3 letters), optionally with BCP 47 subtags.
fn is_language(s: &str) -> bool {
    let mut parts = s.split('-');
    let primary = parts.next().unwrap_or_default();
    (2..=3).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::check_profile;

    const GOOD: &str = r#"
schema: teigeodata/profile/v1
country: NP
iso3: NPL
name: Nepal
languages: [ne, en]
scripts: [Deva, Latn]
admin_levels:
  - { level: 1, english: Province, native: [{ lang: ne, script: Deva, text: "प्रदेश" }] }
  - { level: 2, english: District }
  - { level: 3, english: Local level }
unit_types:
  - id: rural_municipality
    level: 3
    english: Rural Municipality
    expected_count: 460
    abbreviations: [{ text: RM, status: proposed }]
    source_codes: { codab: "4" }
  - id: municipality
    level: 3
    english: Municipality
    source_codes: { codab: "3" }
    source_classes: [Q3492039]
former_unit_types:
  - english: Village Development Committee
    level: 4
    source_classes: [A.ADM4H]
    evidence: [{ kind: official, detail: "replaced 2017-03-10" }]
droppable_suffixes:
  - { text: Dham, status: proposed }
latin_spellings:
  - { text: v, means: b, status: proposed }
sources:
  codab: { unit_type_code: { field: adm3_pcode, offset: 6, length: 1 } }
"#;

    fn profiles() -> BTreeSet<String> {
        BTreeSet::from(["ne-Deva".to_string(), "hi-Deva".to_string()])
    }

    #[test]
    fn accepts_a_valid_profile() {
        let p = check_profile("np", GOOD, (&profiles(), &BTreeSet::new()));
        assert!(p.is_empty(), "{p:?}");
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of cases, one per rule")]
    fn rejects_each_violation() {
        let cases = [
            ("country: NP", "country: IN", "must be `NP`"),
            ("iso3: NPL", "iso3: np", "three upper-case"),
            (
                "name: Nepal",
                "name: Nepal\nwikidata: P837",
                "Wikidata item ID",
            ),
            (
                "name: Nepal",
                "name: Nepal\nphonetic_key: soundex",
                "phonetic_key `soundex`",
            ),
            ("languages: [ne, en]", "languages: [nepali, en]", "BCP 47"),
            (
                "scripts: [Deva, Latn]",
                "scripts: [Deva, Latn]\nromanise: [ne-Beng]",
                "no profile",
            ),
            (
                "scripts: [Deva, Latn]",
                "scripts: [Latn]\nromanise: [ne-Deva]",
                "does not list",
            ),
            (
                "scripts: [Deva, Latn]",
                "scripts: [Deva, Latin]",
                "ISO 15924",
            ),
            (
                "level: 2, english: District",
                "level: 4, english: District",
                "out of order",
            ),
            (
                "    level: 3\n    english: Municipality",
                "    level: 9\n    english: Municipality",
                "not in admin_levels",
            ),
            ("id: municipality", "id: rural_municipality", "duplicate id"),
            (
                "source_codes: { codab: \"3\" }",
                "source_codes: { codab: \"4\" }",
                "is used by",
            ),
            (
                "source_codes: { codab: \"3\" }",
                "source_codes: { codab: \"33\" }",
                "must have length",
            ),
            (
                "source_codes: { codab: \"3\" }",
                "source_codes: { osm: \"3\" }",
                "not declared",
            ),
            (
                "{ text: RM, status: proposed }",
                "{ text: RM, status: accepted }",
                "need evidence",
            ),
            (
                "    level: 4\n    source_classes",
                "    source_classes",
                "need the level",
            ),
            (
                "[A.ADM4H]",
                "[Q3492039]",
                "also a current unit type's class",
            ),
            ("[A.ADM4H]", "[\"A.ADM4H|Q1\"]", "must be one class"),
            ("text: \"प्रदेश\"", "text: \"প্রদেশ\"", "outside Deva"),
            (
                "{ text: v, means: b,",
                "{ text: v, means: v,",
                "two different runs",
            ),
            (
                "{ text: v, means: b,",
                "{ text: V, means: b,",
                "two different runs",
            ),
            (
                "{ text: v, means: b, status: proposed }",
                "{ text: v, means: b, status: accepted }",
                "need evidence",
            ),
            (
                "scripts: [Deva, Latn]",
                "scripts: [Deva, Latn]\ntransliterate: [ne-Latn-Deva]",
                "no profile data/xlit/ne-Latn-Deva.yaml",
            ),
            (
                "scripts: [Deva, Latn]",
                "scripts: [Deva, Latn]\nname_donors: [{ to: ne, script: Deva, from: [mai, ne], status: proposed }]",
                "donors must be distinct",
            ),
            (
                "scripts: [Deva, Latn]",
                "scripts: [Deva, Latn]\nname_donors: [{ to: hi, script: Deva, from: [mai], status: proposed }]",
                "the target must be",
            ),
            (
                "name: Nepal",
                "name: Nepal\ncapital: Kathmandu",
                "not a valid profile",
            ),
        ];
        for (from, to, expect) in cases {
            assert!(GOOD.contains(from), "test setup: `{from}` not found");
            let bad = GOOD.replacen(from, to, 1);
            let p = check_profile("np", &bad, (&profiles(), &BTreeSet::new()));
            assert!(
                p.iter().any(|m| m.contains(expect)),
                "expected `{expect}` for `{to}`, got {p:?}"
            );
        }
    }
}
