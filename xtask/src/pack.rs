//! `cargo xtask check-pack <pack.tgd> [--lite]`: the licence gate on a built pack (G-lic,
//! D-126). The pack opens with every section's hash verified; its manifest states the build's
//! licence (`odbl` main, `cc-by-4.0` lite, ADR-0002) and carries the sources' notices; in a
//! lite pack every notice belongs only to sources whose licence class the lite build may read
//! (`CLEAN_ROOM.md` rule 2). A notice no pinned source states is refused: the pack cannot say
//! where it came from. A reviewed name's source (D-359) is stated by its country's
//! `reviewed-sources.yaml`, whose `credit` counts as a notice when the build reads its class
//! (D-360).
//!
//! G-name (D-408, TG-37): the pack's country row answers, through `Engine::name_in`, the
//! common name its country's profile states in each language (`common_names`), so an app
//! that asks for a country's name in Nepali gets नेपाल, never the legal long form.
//!
//! G-wire (D-135): the pack's wire bytes per component ([`crate::wire`]) add up to its
//! transport asset, and each component the country budgets (`wire_kb`) fits.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use teigeodata_core::table::Table;
use teigeodata_format::{Encoding, Pack, Tag};

use crate::sources::LITE;

#[derive(Deserialize)]
struct Lock {
    #[serde(default, rename = "source")]
    sources: Vec<Source>,
    /// The reviewed names' sources with a credit, from every country (D-360).
    #[serde(skip)]
    credits: Vec<Source>,
}

/// A country's `reviewed-sources.yaml`: only what G-lic reads.
#[derive(Deserialize)]
struct Reviewed {
    sources: Vec<ReviewedSource>,
}

#[derive(Deserialize)]
struct ReviewedSource {
    prefix: String,
    class: String,
    #[serde(default)]
    credit: Option<String>,
}

/// Every country's reviewed-name sources that carry a credit, as sources of notices.
fn reviewed_credits(root: &Path) -> Result<Vec<Source>, String> {
    let dir = root.join("data/countries");
    let mut out = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path().join("reviewed-sources.yaml"))
        .filter(|p| p.is_file())
        .collect();
    entries.sort();
    for path in entries {
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let r: Reviewed =
            serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        out.extend(r.sources.into_iter().filter_map(|s| {
            s.credit.map(|c| Source {
                id: format!("reviewed source {}", s.prefix),
                licence_class: s.class,
                attribution: c.trim().to_owned(),
            })
        }));
    }
    Ok(out)
}

#[derive(Deserialize)]
struct Source {
    id: String,
    licence_class: String,
    attribution: String,
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<String, Vec<String>> {
    let one = |e: String| vec![e];
    let lite = args.iter().any(|a| a == "--lite");
    let usage = || one("usage: cargo xtask check-pack <pack.tgd> [--lite] [--dump <dir>]".into());
    let dump = args
        .iter()
        .position(|a| a == "--dump")
        .map(|i| args.get(i + 1).ok_or_else(usage))
        .transpose()?;
    let path = args
        .iter()
        .find(|a| !a.starts_with("--") && Some(*a) != dump)
        .ok_or_else(usage)?;
    let bytes = fs::read(path).map_err(|e| one(format!("{path}: {e}")))?;
    let pack = Pack::open_verified(&bytes).map_err(|e| one(format!("{path}: {e}")))?;
    let lock_text =
        fs::read_to_string(root.join("data/sources.lock")).map_err(|e| one(e.to_string()))?;
    let mut lock: Lock =
        toml::from_str(&lock_text).map_err(|e| one(format!("sources.lock: {e}")))?;
    lock.credits = reviewed_credits(root).map_err(one)?;
    let m = pack.manifest();
    let problems = check(m.text(Tag::LICENCE), m.attribution(), lite, &lock);
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|p| format!("{path}: {p}"))
            .collect());
    }
    if let Some(dir) = dump {
        // Each section's stored bytes, for measuring compression and component sizes.
        fs::create_dir_all(dir).map_err(|e| one(format!("{dir}: {e}")))?;
        let put = |name: String, bytes: &[u8]| {
            let file = Path::new(dir).join(name);
            fs::write(&file, bytes).map_err(|e| one(format!("{}: {e}", file.display())))
        };
        for s in pack.sections() {
            put(format!("{}.bin", s.kind()), s.bytes())?;
            // A column table's columns too: what a field-level download would fetch.
            if s.encoding() == Encoding::TABLE
                && let Ok(t) = Table::parse(s.bytes())
            {
                for id in t.ids() {
                    if let Some(b) = t.column_bytes(id) {
                        put(format!("{}.col{id}.bin", s.kind()), b)?;
                    }
                }
            }
        }
    }
    let named = common_names(root, m.address(), &bytes).map_err(|p| {
        p.into_iter()
            .map(|p| format!("{path}: G-name: {p}"))
            .collect::<Vec<_>>()
    })?;
    let texts = valid_text(&pack).map_err(|p| {
        p.into_iter()
            .map(|p| format!("{path}: G-text: {p}"))
            .collect::<Vec<_>>()
    })?;
    let wire = crate::wire::Wire::measure(&bytes).map_err(|e| one(format!("{path}: {e}")))?;
    let budget = crate::recipe::wire_kb(root, m.address()).map_err(one)?;
    let problems = wire.gate(&budget);
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|p| format!("{path}: G-wire: {p}"))
            .collect());
    }
    let notices = m.attribution().map_or(0, |a| a.lines().count());
    Ok(format!(
        "{}{}pack ok: {path} ({} build), {notices} notices, sections verified, {texts} names valid text, {named} common names, wire within {} budgets",
        sizes(&pack, bytes.len()),
        wire.report(),
        if lite { "lite" } else { "main" },
        budget.len()
    ))
}

/// G-name: each common name the profile of the pack's country states (`address`) is what
/// `name_in` answers for the pack's country rows; the number checked. A pack with no country
/// row (a part) or a country with no stated names checks none.
fn common_names(root: &Path, address: &str, bytes: &[u8]) -> Result<usize, Vec<String>> {
    use teigeodata_core::PlaceKind;
    use teigeodata_engine::{Engine, Layer, LayerOptions};
    let want = crate::data::common_names(root, address).map_err(|e| vec![e])?;
    if want.is_empty() {
        return Ok(0);
    }
    let mut e = Engine::new();
    let layer = e.add(
        Layer::from_bytes(bytes.to_vec(), LayerOptions::default())
            .map_err(|x| vec![x.to_string()])?,
    );
    let rows = e.layers().next().map_or(0, Layer::rows);
    let (mut problems, mut checked, mut buf) = (Vec::new(), 0, [0_u8; 1024]);
    for row in 0..rows {
        let row = u32::try_from(row).map_err(|x| vec![x.to_string()])?;
        let Some(p) = e.at_row(layer, row).map_err(|x| vec![x.to_string()])? else {
            continue;
        };
        if p.kind != Some(PlaceKind::Country) {
            continue;
        }
        for c in &want {
            let got = e
                .name_in(&p, &c.lang, &mut buf)
                .map_err(|x| vec![x.to_string()])?
                .map(|(t, _)| t.to_owned());
            if got.as_deref() != Some(c.text.as_str()) {
                problems.push(format!(
                    "{}: name_in({}) is \"{}\", the profile states \"{}\" ({})",
                    p.id,
                    c.lang,
                    got.as_deref().unwrap_or("no name"),
                    c.text,
                    c.source
                ));
            }
            checked += 1;
        }
    }
    if problems.is_empty() {
        Ok(checked)
    } else {
        Err(problems)
    }
}

/// The most G-text problems listed; past it, a count.
const TEXT_PROBLEMS: usize = 20;

/// G-text (TG-40): every name the pack stores, in every NAMES part, is valid text in its
/// script ([`teigeodata_names::text::flaw`]: NFC, no broken conjunct, no stray joiner). The
/// number of names checked; a pack without NAMES checks none.
fn valid_text(pack: &Pack<'_>) -> Result<usize, Vec<String>> {
    use teigeodata_format::Kind;
    use teigeodata_format::names::{NameSet, TEXT_BUFFER};
    if pack.section(Kind::NAMES).is_none() {
        return Ok(0);
    }
    let names = NameSet::open(pack.parts(Kind::NAMES)).map_err(|e| vec![format!("NAMES: {e}")])?;
    let (mut problems, mut flawed, mut checked) = (Vec::new(), 0_usize, 0_usize);
    let mut buf = [0_u8; TEXT_BUFFER];
    for row in 0..names.len() {
        for name in names.names(row) {
            let text = name
                .text(&mut buf)
                .map_err(|e| vec![format!("row {row}: {e}")])?;
            checked += 1;
            if let Some(f) = teigeodata_names::text::flaw(text) {
                flawed += 1;
                if problems.len() < TEXT_PROBLEMS {
                    problems.push(format!("row {row}: {text:?} is {f}"));
                }
            }
        }
    }
    if flawed > problems.len() {
        problems.push(format!("and {} more", flawed - problems.len()));
    }
    if problems.is_empty() {
        Ok(checked)
    } else {
        Err(problems)
    }
}

/// Each section's stored bytes, items and share of the file, largest first: what a component
/// split would download.
fn sizes(pack: &Pack<'_>, total: usize) -> String {
    use std::fmt::Write as _;
    let mut rows: Vec<(String, usize, u64)> = pack
        .sections()
        .map(|s| (s.kind().to_string(), s.bytes().len(), s.item_count()))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out = String::from("| Section | Bytes | Items | Share |\n|---|--:|--:|--:|\n");
    let mut sum = 0;
    for (kind, n, items) in rows {
        sum += n;
        #[allow(clippy::cast_precision_loss, reason = "byte counts far below 2^52")]
        let share = n as f64 * 100.0 / total.max(1) as f64;
        let _ = writeln!(out, "| {kind} | {n} | {items} | {share:.1}% |");
    }
    let _ = writeln!(
        out,
        "| head and padding | {} | | |\n",
        total.saturating_sub(sum)
    );
    out
}

/// The licence and notices of a pack against its build: the problems found.
fn check(licence: Option<&str>, attribution: Option<&str>, lite: bool, lock: &Lock) -> Vec<String> {
    let mut problems = Vec::new();
    let want = if lite { "cc-by-4.0" } else { "odbl" };
    if licence != Some(want) {
        problems.push(format!(
            "licence {licence:?}, a {} build states {want}",
            if lite { "lite" } else { "main" }
        ));
    }
    let Some(text) = attribution else {
        problems.push("no attribution: every pack carries its sources' notices (D-126)".into());
        return problems;
    };
    // A reviewed source's credit counts only when the build reads its class (D-360).
    let reads = |class: &str| LITE.contains(&class) || (!lite && class == "odbl");
    for line in text.lines() {
        let owners: Vec<&Source> = lock
            .sources
            .iter()
            .chain(lock.credits.iter().filter(|s| reads(&s.licence_class)))
            .filter(|s| s.attribution == line)
            .collect();
        if owners.is_empty() {
            problems.push(format!("notice {line:?} is stated by no pinned source"));
            continue;
        }
        if lite {
            for s in owners
                .iter()
                .filter(|s| !LITE.contains(&s.licence_class.as_str()))
            {
                problems.push(format!(
                    "a lite pack carries the notice of {} ({}), which the lite build may not read",
                    s.id, s.licence_class
                ));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::{Lock, check};

    const LOCK: &str = r#"
[[source]]
id = "osm"
licence_class = "odbl"
attribution = "© OpenStreetMap contributors"

[[source]]
id = "gn"
licence_class = "cc-by"
attribution = "GeoNames, CC BY 4.0"
"#;

    #[test]
    fn a_lite_pack_carries_only_lite_notices() {
        let lock: Lock = toml::from_str(LOCK).unwrap();
        let both = Some("© OpenStreetMap contributors\nGeoNames, CC BY 4.0");
        let none: [String; 0] = [];
        assert_eq!(check(Some("odbl"), both, false, &lock), none);
        assert_eq!(
            check(Some("cc-by-4.0"), Some("GeoNames, CC BY 4.0"), true, &lock),
            none
        );
        let p = check(Some("cc-by-4.0"), both, true, &lock);
        assert_eq!(p.len(), 1);
        assert!(p[0].contains("osm (odbl)"), "{p:?}");
        // The licence must match the build, every notice must be a pinned source's, and a
        // pack without notices fails.
        assert!(
            check(Some("odbl"), Some("GeoNames, CC BY 4.0"), true, &lock)[0].contains("licence")
        );
        assert!(
            check(Some("odbl"), Some("Someone else"), false, &lock)[0].contains("no pinned source")
        );
        assert!(check(Some("odbl"), None, false, &lock)[0].contains("no attribution"));
    }

    #[test]
    fn a_reviewed_sources_credit_counts_when_the_build_reads_it() {
        let mut lock: Lock = toml::from_str(LOCK).unwrap();
        let credit = |class: &str, text: &str| super::Source {
            id: "reviewed".into(),
            licence_class: class.into(),
            attribution: text.into(),
        };
        lock.credits = vec![credit("government", "Gov"), credit("share-alike", "Wiki")];
        let none: [String; 0] = [];
        let gov = Some("GeoNames, CC BY 4.0\nGov");
        assert_eq!(check(Some("cc-by-4.0"), gov, true, &lock), none);
        assert_eq!(check(Some("odbl"), gov, false, &lock), none);
        let wiki = Some("GeoNames, CC BY 4.0\nWiki");
        assert!(check(Some("odbl"), wiki, false, &lock)[0].contains("no pinned source"));
    }

    #[test]
    fn the_reviewed_sources_files_read() {
        let credits = super::reviewed_credits(&super::super::workspace_root()).unwrap();
        assert!(credits.iter().any(|s| s.licence_class == "government"));
    }

    /// The lite classes here and in the forge's licence gate are one list.
    #[test]
    fn the_forge_gates_lite_with_the_same_classes() {
        let root = super::super::workspace_root();
        let src =
            std::fs::read_to_string(root.join("forge/crates/forge/src/build/mod.rs")).unwrap();
        let start = src.find("pub(crate) const LITE").unwrap();
        let list = &src[start..start + src[start..].find("];").unwrap()];
        let forge: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
        assert_eq!(forge, super::LITE);
    }
}
