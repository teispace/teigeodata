//! A person-facing label for a point, and the context that tells places of one name apart
//! (TG-39, TG-41, D-406).
//!
//! [`Engine::label_at`] answers "where am I" as a person would say it: the settlement or
//! locality they stand in, else the smallest admin unit with a human name, with the units
//! around it, coarse to fine, for context. [`Engine::distinguish`] gives each place in a list
//! the fewest ancestors that make its row read differently from every other row, as a
//! picker shows "Jogichaur, Dailekh" beside "Jogichaur, Jumla".
//!
//! Both are world-general (P16): they read the kinds, admin levels and names the packs carry,
//! never a country's rules. A name is a code, never a label, when it holds a digit in any
//! script (a ward "Kathmandu-1", a numbered sector), so a person is never told they are in a
//! number while a named place holds the point.

use teigeodata_core::{E6, PlaceKind, Point};

use crate::query::{LOCALITY_RADIUS_M, Near, Place, SETTLEMENT_RADIUS_M, Scratch};
use crate::{Engine, Error};

/// The places asked for around a point when looking for the settlement or locality that holds
/// it: enough for a dense town's neighbours without walking the index far.
const LABEL_CANDIDATES: usize = 16;

/// The longest name decoded to judge it, in bytes; a longer name is judged by its first
/// [`NAME_PROBE`] bytes' worth, which is never short of a digit that matters.
const NAME_PROBE: usize = 1024;

/// What [`Engine::label_at`] answers.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PlaceLabel {
    /// The place to name: the settlement or locality holding the point, else the smallest
    /// admin unit with a human name, else the nearest place.
    pub label: Place,
    /// The units around the label that hold the point, coarse to fine (the country first),
    /// each with a human name; the label itself is not among them.
    pub context: Vec<Place>,
    /// The great-circle distance from the point to the label's own point, in metres.
    pub meters: f64,
    /// How the label was found, from the surest to the least sure.
    pub basis: LabelBasis,
}

/// How [`Engine::label_at`] found its label: an app may say "near" for the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LabelBasis {
    /// A settlement or locality within its radius ([`SETTLEMENT_RADIUS_M`],
    /// [`LOCALITY_RADIUS_M`]) of the point, in the units that hold it.
    Settlement,
    /// The smallest admin unit holding the point by its outline, with a human name.
    Unit,
    /// No outline holds the point and no settlement is that close: the nearest place.
    Nearest,
}

impl Engine {
    /// A person-facing label for `at` (TG-39): the settlement or locality within its radius
    /// that a person would name first, else the smallest admin unit holding `at` whose name is
    /// not a code, else the nearest place; with the named units holding `at`, coarse to fine,
    /// as its context. `None` when no pack holds a place at all.
    ///
    /// A settlement across a border never labels a point: the candidates are those
    /// [`reverse_in_country`](Self::reverse_in_country) keeps. One admin lookup and one
    /// bounded nearest-place query; no allocation past `s` and the answer.
    ///
    /// # Errors
    /// [`Error::Integrity`] if a section it reads is corrupt.
    pub fn label_at(&self, at: Point<E6>, s: &mut Scratch) -> Result<Option<PlaceLabel>, Error> {
        let mut units = Vec::new();
        self.admin_at(at.to_e7(), s, &mut units)?;
        let mut buf = [0_u8; NAME_PROBE];
        let mut context = Vec::with_capacity(units.len());
        for u in units {
            if self.has_human_name(&u, &mut buf)? {
                context.push(u);
            }
        }
        let mut near: Vec<Near> = Vec::new();
        self.reverse_in_country(at, LABEL_CANDIDATES, s, &mut near)?;
        for n in &near {
            let radius = match n.place.kind {
                Some(PlaceKind::Settlement) => SETTLEMENT_RADIUS_M,
                Some(PlaceKind::Locality) => LOCALITY_RADIUS_M,
                _ => continue,
            };
            if n.meters <= radius && self.has_human_name(&n.place, &mut buf)? {
                context.retain(|u| u.id != n.place.id);
                return Ok(Some(PlaceLabel {
                    label: n.place,
                    context,
                    meters: n.meters,
                    basis: LabelBasis::Settlement,
                }));
            }
        }
        if let Some(unit) = context.pop() {
            return Ok(Some(PlaceLabel {
                meters: meters_to(at, &unit),
                label: unit,
                context,
                basis: LabelBasis::Unit,
            }));
        }
        Ok(near.first().map(|n| PlaceLabel {
            label: n.place,
            context,
            meters: n.meters,
            basis: LabelBasis::Nearest,
        }))
    }

    /// For each place of `places`, in order, the fewest of its ancestors, nearest first, that
    /// make its row read differently from every other row (TG-41): none for a place whose
    /// name no other row shares, the parent where that tells them apart, then the
    /// grandparent, and so on. Rows that stay alike up to the root (one place listed twice)
    /// get their whole chain. Ancestors whose names are codes are skipped, so a ward never
    /// tells two villages apart when their municipalities can. Names compare by their
    /// canonical text.
    ///
    /// O(rows × depth) ancestor reads and name decodes; `out` is cleared and holds one entry
    /// per place.
    ///
    /// # Errors
    /// [`Error::Integrity`] if a section it reads is corrupt; [`Error::Format`] never, as
    /// names are decoded into a buffer of the format's maximum name length.
    pub fn distinguish(&self, places: &[Place], out: &mut Vec<Vec<Place>>) -> Result<(), Error> {
        out.clear();
        let mut buf = [0_u8; NAME_PROBE];
        // Each row: its own name, then its named ancestors' names, nearest first.
        let mut keys: Vec<Vec<String>> = Vec::with_capacity(places.len());
        let mut chains: Vec<Vec<Place>> = Vec::with_capacity(places.len());
        let mut up = Vec::new();
        for p in places {
            self.ancestors(p, &mut up)?;
            let mut chain = Vec::with_capacity(up.len());
            let mut key = vec![self.canonical_text(p, &mut buf)?];
            for a in &up {
                if self.has_human_name(a, &mut buf)? {
                    key.push(self.canonical_text(a, &mut buf)?);
                    chain.push(*a);
                }
            }
            keys.push(key);
            chains.push(chain);
        }
        for (i, (own, mut chain)) in keys.iter().zip(chains).enumerate() {
            let need = (0..=chain.len())
                .find(|&depth| {
                    keys.iter()
                        .enumerate()
                        .all(|(j, other)| j == i || !same_prefix(own, other, depth + 1))
                })
                .unwrap_or(chain.len());
            chain.truncate(need);
            out.push(chain);
        }
        Ok(())
    }

    /// Whether `place`'s canonical name is a human name: present and free of digits in any
    /// script.
    fn has_human_name(&self, place: &Place, buf: &mut [u8]) -> Result<bool, Error> {
        Ok(match self.name(place, buf) {
            Ok(Some(name)) => is_human_name(name),
            Ok(None) => false,
            Err(Error::Format(_)) => true,
            Err(e) => return Err(e),
        })
    }

    /// `place`'s canonical name, empty when it has none.
    fn canonical_text(&self, place: &Place, buf: &mut [u8]) -> Result<String, Error> {
        Ok(match self.name(place, buf) {
            Ok(name) => name.unwrap_or_default().to_owned(),
            Err(Error::Format(_)) => String::new(),
            Err(e) => return Err(e),
        })
    }
}

/// Whether a name reads as a name rather than a code: not empty, and no decimal digit in any
/// script ([`teigeodata_core::digit::decimal`]: Devanagari, Arabic-Indic and the rest).
#[must_use]
pub(crate) fn is_human_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name
            .chars()
            .any(|c| teigeodata_core::digit::decimal(c).is_some())
}

/// Whether `a` and `b` agree on their first `n` names (a key shorter than `n` agrees only
/// where both end together).
fn same_prefix(a: &[String], b: &[String], n: usize) -> bool {
    a.iter().take(n).eq(b.iter().take(n))
}

/// The great-circle distance from `at` to `place`'s point, in metres.
fn meters_to(at: Point<E6>, place: &Place) -> f64 {
    let deg = |v: i32| f64::from(v) * 1e-6;
    crate::meters_between(
        deg(at.lat()),
        deg(at.lon()),
        deg(place.point.lat()),
        deg(place.point.lon()),
    )
}

#[cfg(test)]
mod tests {
    use super::{is_human_name, same_prefix};

    #[test]
    fn a_name_with_a_digit_in_any_script_is_a_code() {
        for code in ["Kathmandu-1", "काठमाडौं-१", "Sector 7", "١٢", "", "  "] {
            assert!(!is_human_name(code), "{code:?}");
        }
        for name in ["Kathmandu", "काठमाडौं", "Jogichaur", "Saint-Denis", "Ōsaka"]
        {
            assert!(is_human_name(name), "{name:?}");
        }
    }

    #[test]
    fn rows_agree_only_as_far_as_their_names_go() {
        let k = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let a = k(&["Jogichaur", "Dailekh"]);
        let b = k(&["Jogichaur", "Jumla"]);
        assert!(same_prefix(&a, &b, 1));
        assert!(!same_prefix(&a, &b, 2));
        assert!(same_prefix(&a, &a, 5));
    }
}
