//! Admin records of the points sources (D-110): a cluster with no settlement or locality whose
//! records are admin units (`GeoNames` `A.*`, Wikidata or OSM admin items) either names a
//! current unit of the boundary source, or a former one, or neither.
//!
//! - **Linked:** the cluster names a current unit when one of its names matches one of the
//!   unit's by fold, join or phonetic key (also romanised), and the unit holds the cluster's
//!   point, at the source's level first (`GeoNames` `ADM<n>`) and then any level; failing
//!   that, the matching unit whose outline is nearest the point, within [`NEAR_M`], of the
//!   source's level, or of any level for a record with no class (a Wikidata item: Nepal's
//!   newer districts carry points 16–17 km outside their outlines). Never for a division. The unit takes the records' keys (so their IDs resolve to it) and their names,
//!   under the collision rule of D-060 (Wikidata lists Hetauda as an alias of Makwanpur
//!   District). A country record (`PCLI`) links to the country.
//! - **Former:** an unlinked `ADM<n>H` with `n` ≤ [`MAX_FORMER_LEVEL`] becomes a place of its
//!   own, an admin unit flagged former, whose parent is the current unit one level up that
//!   holds its point (schema: former units stay, linked to their successors). Deeper former
//!   units (Nepal's 36,035 former wards, `ADM5H`) are numbered parts, left out.
//! - **Division:** an unlinked `ADMD` ("an administrative division, undifferentiated") is a
//!   locality: in Nepal these are villages.
//! - Anything else is counted and left out.

use std::collections::{HashMap, HashSet};

use crate::aliases::rules::Rules;
use crate::links::haversine_e7;

use super::{Level, Place, PlaceName};

/// The farthest a unit's outline may be from a record that names it, when the record's point is
/// outside the unit.
pub(super) const NEAR_M: f64 = 30_000.0;

/// The deepest former level kept as places.
pub(super) const MAX_FORMER_LEVEL: u8 = 4;

/// What an admin record says it is, from its source class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    /// `ADM<n>`, a current unit of level `n`.
    Current(u8),
    /// `ADM<n>H`, a former unit of level `n`.
    Former(u8),
    /// `ADMD`, an undifferentiated division.
    Division,
    /// `PCLI` and the like: the country.
    Country,
    /// Any other admin record (Wikidata, OSM): level unknown.
    Other,
}

impl Class {
    /// The class of a `GeoNames` feature (`A.ADM3`, `A.ADM4H`, `A.ADMD`, `A.PCLI`).
    pub(super) fn of(class: &str) -> Self {
        let Some(code) = class.strip_prefix("A.") else {
            return Self::Other;
        };
        if code.starts_with("PCL") {
            return Self::Country;
        }
        if code == "ADMD" || code == "ADMDH" {
            return Self::Division;
        }
        let Some(rest) = code.strip_prefix("ADM") else {
            return Self::Other;
        };
        let (digits, former) = match rest.strip_suffix('H') {
            Some(d) => (d, true),
            None => (rest, false),
        };
        match digits.parse::<u8>() {
            Ok(n) if former => Self::Former(n),
            Ok(n) => Self::Current(n),
            Err(_) => Self::Other,
        }
    }

    /// The most specific class among a cluster's records: a stated level wins over none.
    pub(super) fn of_cluster<'c>(classes: impl IntoIterator<Item = &'c str>) -> Self {
        let rank = |c: Self| match c {
            Self::Country => 5,
            Self::Current(_) => 4,
            Self::Former(_) => 3,
            Self::Division => 2,
            Self::Other => 1,
        };
        classes
            .into_iter()
            .map(Self::of)
            .max_by_key(|&c| rank(c))
            .unwrap_or(Self::Other)
    }

    /// The level the class states.
    const fn level(self) -> Option<u8> {
        match self {
            Self::Current(n) | Self::Former(n) => Some(n),
            _ => None,
        }
    }
}

/// The level a record's names state: the one level whose word (`words`: the profile's level and
/// unit-type words, folded, each with its level) ends one of `names` as a word of its own
/// ("Kathmandu District", "काठमाडौं जिल्ला"). `None` when no name ends in one, or names end in
/// words of two levels.
pub(super) fn stated_level(names: &[&str], words: &[(String, u8)]) -> Option<u8> {
    let mut found: Option<u8> = None;
    for n in names {
        let f = teigeodata_names::fold(n);
        for (w, level) in words {
            if ends_with_word(&f, w) {
                if found.is_some_and(|l| l != *level) {
                    return None;
                }
                found = Some(*level);
            }
        }
    }
    found
}

/// Whether folded `name` ends in `word` as a word of its own, after a head of its own.
fn ends_with_word(name: &str, word: &str) -> bool {
    name.strip_suffix(word)
        .is_some_and(|head| head.ends_with(' ') && head.len() > 1)
}

/// Whether `name` ends in one of `words` (folded) as a word of its own ([`stated_level`]'s test).
fn ends_in_word(name: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return false;
    }
    let f = teigeodata_names::fold(name);
    words.iter().any(|w| ends_with_word(&f, w))
}

/// The current units, ready for matching.
pub(super) struct Units<'a> {
    /// Match key of a unit name → the units with it (place indexes).
    by_key: HashMap<String, Vec<usize>>,
    /// Unit key → place index.
    index: HashMap<&'a str, usize>,
    /// Unit key → its outline (level index, polygon index).
    outline: HashMap<&'a str, (usize, usize)>,
    places: &'a [Place],
    levels: &'a [Level],
    /// The profile's level words, folded, each with its level ([`stated_level`]).
    words: &'a [(String, u8)],
    /// The profile's former unit type words, folded (D-421).
    former: &'a [String],
    /// The source classes of the former unit types, each with its type's level (D-427).
    former_classes: &'a [(String, u8)],
    /// The source classes that state a current unit (D-427).
    current_classes: &'a [String],
    current_suffixes: &'a [(String, u8)],
}

impl<'a> Units<'a> {
    pub(super) fn new(places: &'a [Place], levels: &'a [Level], rules: &Rules<'_>) -> Self {
        let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, p) in places.iter().enumerate() {
            for k in rules.anchor(p.names.iter().map(|n| n.text.as_str())) {
                by_key.entry(k).or_default().push(i);
            }
        }
        let index = places
            .iter()
            .enumerate()
            .map(|(i, p)| (p.key.as_str(), i))
            .collect();
        let outline = levels
            .iter()
            .enumerate()
            .flat_map(|(l, level)| {
                level
                    .keys
                    .iter()
                    .enumerate()
                    .map(move |(i, k)| (k.as_str(), (l, i)))
            })
            .collect();
        Self {
            by_key,
            index,
            outline,
            places,
            levels,
            words: &[],
            former: &[],
            former_classes: &[],
            current_classes: &[],
            current_suffixes: &[],
        }
    }

    /// The units reading levels and refusing former unit types by `profile`'s words.
    pub(super) fn of_profile(
        places: &'a [Place],
        levels: &'a [Level],
        rules: &Rules<'_>,
        profile: &'a super::Profile,
    ) -> Self {
        Self::new(places, levels, rules)
            .stating(&profile.stated_levels)
            .refusing(&profile.former_words)
            .classing(
                &profile.former_classes,
                &profile.current_classes,
                &profile.current_suffixes,
            )
    }

    /// The units telling former records by their source classes (D-427): `former`, each with
    /// its type's level, `current`, the classes that state a current unit, and `suffixes`, the
    /// current unit types' abbreviations as written, each with its level.
    pub(super) const fn classing(
        mut self,
        former: &'a [(String, u8)],
        current: &'a [String],
        suffixes: &'a [(String, u8)],
    ) -> Self {
        self.former_classes = former;
        self.current_classes = current;
        self.current_suffixes = suffixes;
        self
    }

    /// The level of the former unit type a cluster of records, each `(source class, name)`, is,
    /// when one record has a former type's class and none states a current unit (D-427).
    ///
    /// A source class may list several (`Q1530705|Q29467088`, Wikidata's item of a village
    /// committee that is also today's rural municipality): such a record states a current unit,
    /// and the cluster links as before. A `GeoNames` `ADM<n>` (no `H`) states a current unit.
    /// So does a record whose name states another level than the former type's, by a level
    /// word or a current type's abbreviation as written: `GeoNames` classes the municipalities
    /// of then as Nepal's committees are (`ADM4H`), but names them "KathmanduN.P.", the body
    /// today's municipality continues.
    pub(super) fn former_by_class<'c>(
        &self,
        records: impl Iterator<Item = (&'c str, &'c str)>,
    ) -> Option<u8> {
        if self.former_classes.is_empty() {
            return None;
        }
        let mut former = None;
        for (class, name) in records {
            let stated = stated_level(&[name], self.words).or_else(|| {
                self.current_suffixes
                    .iter()
                    .find(|(a, _)| name.len() > a.len() && name.ends_with(a.as_str()))
                    .map(|(_, level)| *level)
            });
            for c in class.split('|') {
                if matches!(Class::of(c), Class::Current(_) | Class::Country)
                    || self.current_classes.iter().any(|k| k == c)
                {
                    return None;
                }
                if let Some((_, level)) = self.former_classes.iter().find(|(k, _)| k == c) {
                    if stated.is_some_and(|l| l != *level) {
                        return None;
                    }
                    former.get_or_insert(*level);
                }
            }
        }
        former
    }

    /// The units refusing a record named as a former unit type (`words`, folded; D-421).
    pub(super) const fn refusing(mut self, words: &'a [String]) -> Self {
        self.former = words;
        self
    }

    /// The units reading a record's level from its names with `words` ([`stated_level`]).
    pub(super) const fn stating(mut self, words: &'a [(String, u8)]) -> Self {
        self.words = words;
        self
    }

    /// The current unit a cluster with these names, at `point`, names; its place index.
    pub(super) fn find(
        &self,
        class: Class,
        point: (i32, i32),
        names: &[&str],
        rules: &Rules<'_>,
    ) -> Option<usize> {
        // A record named as a unit type the country no longer has (Nepal's "Gandaki Zone",
        // गंडकी अंचल) is that former unit, never the current unit of its name: linked, the
        // province took the zone's names (D-421). Unlinked, a former record stays a former
        // unit of its own under its successor. A former record's level number is no guide:
        // GeoNames numbers Nepal's old ladder (region, zone, district, village committee), so
        // its `ADM3H` Udayapur is today's district at level 2.
        if names.iter().any(|n| ends_in_word(n, self.former)) {
            return None;
        }
        let matching: HashSet<usize> = rules
            .anchor(names.iter().copied())
            .iter()
            .filter_map(|k| self.by_key.get(k))
            .flatten()
            .copied()
            .collect();
        if matching.is_empty() {
            return None;
        }
        // A record of no class (a Wikidata item) states its level by a level word its names end
        // with: Wikidata's "Kathmandu District" is the district, not the metropolitan city of
        // the name that holds the same point (TG-21).
        let want = class.level().or_else(|| {
            (class == Class::Other)
                .then(|| stated_level(names, self.words))
                .flatten()
        });
        // The units holding the point, the source's level first, then deepest first.
        let mut holding: Vec<usize> = self
            .levels
            .iter()
            .rev()
            .filter_map(|l| l.find(point))
            .filter_map(|k| self.index.get(k.as_str()).copied())
            .filter(|i| matching.contains(i))
            .collect();
        holding.sort_by_key(|&i| self.places.get(i).map(|p| p.admin_level) != want);
        if let Some(&i) = holding.first() {
            return Some(i);
        }
        // The point is off its unit: the named unit whose outline is nearest, of the source's
        // level when it states one; a unit with no outline by its point. A division states no
        // level but is a village, never a unit off its point: Mahankal, a former village of
        // Kathmandu, is not Lalitpur's Mahankal 25 km away.
        if want.is_none() && class != Class::Other {
            return None;
        }
        matching
            .iter()
            .filter_map(|&i| Some((i, self.places.get(i)?)))
            .filter(|(_, p)| want.is_none_or(|l| p.admin_level == l))
            .map(|(i, p)| {
                let d = self
                    .outline
                    .get(p.key.as_str())
                    .and_then(|&(l, j)| self.levels.get(l)?.polys.get(j))
                    .map_or_else(
                        || haversine_e7(point, p.point),
                        |poly| poly.distance_m(point),
                    );
                (d, i)
            })
            .filter(|&(d, _)| d < NEAR_M)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, i)| i)
    }

    /// The unit at a place index.
    pub(super) fn place(&self, i: usize) -> Option<&Place> {
        self.places.get(i)
    }

    /// The key of the current unit coarser than `level` that holds `point`: a former unit's
    /// successor.
    pub(super) fn successor(&self, level: u8, point: (i32, i32)) -> Option<String> {
        self.levels
            .iter()
            .rev()
            .filter(|l| l.number < level)
            .find_map(|l| l.find(point))
            .cloned()
    }
}

/// Names one cluster gives the unit it links to.
pub(super) struct Link {
    /// The unit's place index, or `None` for the country.
    pub(super) unit: Option<usize>,
    pub(super) sources: Vec<String>,
    pub(super) names: Vec<PlaceName>,
    pub(super) population: Option<i64>,
}

/// Adds a link's keys and names to its place; returns how many names it added.
pub(super) fn apply(place: &mut Place, link: Link) -> usize {
    let before = place.names.len();
    for n in link.names {
        if !place.names.iter().any(|m| m.same(&n)) {
            place.names.push(n);
        }
    }
    for s in link.sources {
        if !place.sources.contains(&s) {
            place.sources.push(s);
        }
    }
    if place.population.is_none() {
        place.population = link.population;
    }
    place.names.len() - before
}

#[cfg(test)]
mod tests {
    use super::{Class, NEAR_M, Units, stated_level};
    use crate::aliases::rules::Rules;
    use crate::build::{Level, Origin, Place, PlaceName};
    use crate::geom::{GridIndex, Polygon};
    use teigeodata_core::PlaceKind;

    /// D-239: a record off its unit's outline links to the named unit whose outline is
    /// nearest, within `NEAR_M`: of the stated level, or of any level for a record with no class
    /// (Wikidata); never for a division (a village), nor past `NEAR_M`.
    #[test]
    fn a_record_off_its_unit_links_by_the_nearest_outline() {
        // A 0.1° square unit at level 3, its label point in the middle.
        let poly = Polygon {
            rings: vec![vec![
                (0, 0),
                (1_000_000, 0),
                (1_000_000, 1_000_000),
                (0, 1_000_000),
            ]],
        };
        let level = Level {
            number: 3,
            keys: vec!["admin:X1".into()],
            index: GridIndex::new(std::slice::from_ref(&poly), 1_000_000),
            polys: vec![poly],
        };
        let place = Place {
            key: "admin:X1".into(),
            kind: PlaceKind::Admin,
            admin_level: 3,
            flags: 0,
            class: 0,
            point: (500_000, 500_000),
            names: vec![PlaceName {
                text: "Mahankal".into(),
                lang: None,
                kind: None,
                origin: Origin::Official,
            }],
            population: None,
            rank: 0,
            parent: None,
            sources: vec![],
        };
        let (places, levels) = ([place], [level]);
        let mut rules = Rules::new(None, None);
        rules.add_admin("Mahankal");
        rules.finish();
        let units = Units::new(&places, &levels, &rules);
        // 0.25° north of the square's top edge: about 27.8 km from the outline, 33.4 km from
        // the label point, past NEAR_M.
        let off = (500_000, 3_500_000);
        let find = |class, at| units.find(class, at, &["Mahankal"], &rules);
        assert_eq!(find(Class::Other, off), Some(0));
        assert_eq!(find(Class::Current(3), off), Some(0));
        assert_eq!(find(Class::Current(2), off), None);
        assert_eq!(find(Class::Division, off), None);
        // Inside, any class links; past NEAR_M, none.
        assert_eq!(find(Class::Division, (500_000, 500_000)), Some(0));
        const { assert!(NEAR_M < 33_000.0) };
        assert_eq!(find(Class::Other, (500_000, 4_000_000)), None);
    }

    /// TG-21: a record of no class whose name ends in a level word links to the unit of that
    /// level, though a deeper unit of the name holds the same point; with no such word, the
    /// deepest, as before. D-421: a record named as a former unit type never links.
    /// D-427: a cluster classed only as a former unit type is that former unit; one record
    /// stating a current unit (a current class, a `GeoNames` `ADM<n>`) lets it link as before.
    #[test]
    fn a_cluster_classed_as_a_former_type_is_that_former_unit() {
        let mut rules = Rules::new(None, None);
        rules.finish();
        let former = [("A.ADM4H".to_string(), 4), ("Q1530705".to_string(), 4)];
        let current = ["Q29467088".to_string()];
        let words = [(teigeodata_names::fold("Municipality"), 3)];
        let suffixes = [("N.P.".to_string(), 3)];
        let units = Units::new(&[], &[], &rules)
            .classing(&former, &current, &suffixes)
            .stating(&words);
        let of =
            |classes: &[&str]| units.former_by_class(classes.iter().map(|c| (*c, "Bardaghat")));
        assert_eq!(of(&["A.ADM4H"]), Some(4));
        assert_eq!(of(&["", "Q1530705"]), Some(4));
        assert_eq!(
            of(&["A.ADM4H", "Q1530705|Q29467088"]),
            None,
            "also today's unit"
        );
        assert_eq!(
            of(&["A.ADM4H", "A.ADM3"]),
            None,
            "GeoNames states a current unit"
        );
        assert_eq!(of(&["A.ADM3H"]), None, "a class the profile does not list");
        // A municipality of then, named so: the body today's municipality continues.
        let named = |name: &str| units.former_by_class([("A.ADM4H", name)].into_iter());
        assert_eq!(named("Kathmandu N.P."), None);
        assert_eq!(named("KathmanduN.P."), None, "GeoNames writes it joined");
        assert_eq!(
            named("N.P."),
            Some(4),
            "an abbreviation alone names nothing"
        );
        assert_eq!(named("Kathmandu Municipality"), None);
        assert_eq!(named("Bardaghat"), Some(4));
        assert_eq!(of(&[]), None);
        let plain = Units::new(&[], &[], &rules);
        assert_eq!(
            plain.former_by_class([("A.ADM4H", "Bardaghat")].into_iter()),
            None,
            "no profile classes"
        );
    }

    #[test]
    fn a_record_states_its_level_by_its_name() {
        let square = |key: &str, number: u8| {
            let poly = Polygon {
                rings: vec![vec![
                    (0, 0),
                    (1_000_000, 0),
                    (1_000_000, 1_000_000),
                    (0, 1_000_000),
                ]],
            };
            Level {
                number,
                keys: vec![key.into()],
                index: GridIndex::new(std::slice::from_ref(&poly), 1_000_000),
                polys: vec![poly],
            }
        };
        let unit = |key: &str, level: u8| Place {
            key: key.into(),
            kind: PlaceKind::Admin,
            admin_level: level,
            flags: 0,
            class: 0,
            point: (500_000, 500_000),
            names: vec![PlaceName {
                text: "Kathmandu".into(),
                lang: None,
                kind: None,
                origin: Origin::Official,
            }],
            population: None,
            rank: 0,
            parent: None,
            sources: vec![],
        };
        let places = [unit("admin:D", 2), unit("admin:M", 3)];
        let levels = [square("admin:D", 2), square("admin:M", 3)];
        let mut rules = Rules::new(None, None);
        rules.add_admin("Kathmandu");
        rules.finish();
        let words = [
            ("district".to_string(), 2),
            ("जिल्ला".to_string(), 2),
            ("metropolitan city".to_string(), 3),
        ];
        let units = Units::new(&places, &levels, &rules).stating(&words);
        let at = (500_000, 500_000);
        let find = |names: &[&str]| units.find(Class::Other, at, names, &rules);
        // Wikidata's item carries the plain name among its labels; that is what matches.
        assert_eq!(find(&["Kathmandu District", "Kathmandu"]), Some(0));
        assert_eq!(find(&["Kathmandu", "काठमाडौं जिल्ला"]), Some(0));
        assert_eq!(find(&["Kathmandu Metropolitan City", "Kathmandu"]), Some(1));
        assert_eq!(find(&["Kathmandu"]), Some(1));
        // A stated GeoNames level wins over the words.
        let named = ["Kathmandu District", "Kathmandu"];
        assert_eq!(units.find(Class::Current(3), at, &named, &rules), Some(1));
        // A name of a former unit type never links, whatever its class (D-421); a former
        // record of any other name links as before.
        let former = ["zone".to_string()];
        let refusing = Units::new(&places, &levels, &rules)
            .stating(&words)
            .refusing(&former);
        let zone = ["Kathmandu Zone", "Kathmandu"];
        assert_eq!(refusing.find(Class::Former(2), at, &zone, &rules), None);
        assert_eq!(refusing.find(Class::Other, at, &zone, &rules), None);
        assert_eq!(refusing.find(Class::Former(2), at, &named, &rules), Some(0));
        // A name that is only the word, or words of two levels, state nothing.
        assert_eq!(stated_level(&["District"], &words), None);
        assert_eq!(
            stated_level(
                &["Kathmandu District", "Kathmandu Metropolitan City"],
                &words
            ),
            None
        );
    }

    #[test]
    fn classes() {
        assert_eq!(Class::of("A.ADM3"), Class::Current(3));
        assert_eq!(Class::of("A.ADM4H"), Class::Former(4));
        assert_eq!(Class::of("A.ADMD"), Class::Division);
        assert_eq!(Class::of("A.PCLI"), Class::Country);
        assert_eq!(Class::of("A.ADMX"), Class::Other);
        assert_eq!(Class::of("P.PPL"), Class::Other);
        assert_eq!(
            Class::of_cluster(["", "A.ADM3H", "A.ADM2"]),
            Class::Current(2)
        );
        assert_eq!(Class::of_cluster(["", "Q123"]), Class::Other);
        assert_eq!(Class::of_cluster([]), Class::Other);
    }
}
