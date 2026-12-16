//! Places as one blob (D-275): the columns every place query returns, built without a
//! per-row allocation.

use teigeodata_blob::{Blob, Column};
#[cfg(feature = "postal")]
use teigeodata_engine::PostalCode;
use teigeodata_engine::{Engine, Error as EngineError, Place};

use crate::{Error, ErrorCode, Result};

/// Longest name decoded, in bytes (a name longer than this is cut by the engine's error).
const NAME: usize = 1024;

/// Strings of one column in one arena: no allocation per row.
#[derive(Default)]
pub(crate) struct Arena {
    text: String,
    ends: Vec<usize>,
    present: Vec<bool>,
}

impl Arena {
    pub(crate) fn push(&mut self, s: Option<&str>) {
        if let Some(s) = s {
            self.text.push_str(s);
        }
        self.ends.push(self.text.len());
        self.present.push(s.is_some());
    }

    fn push_fmt<T: core::fmt::Display>(&mut self, v: Option<&T>) {
        use core::fmt::Write as _;
        if let Some(v) = v {
            // Writing to a String cannot fail.
            let _ = write!(self.text, "{v}");
        }
        self.ends.push(self.text.len());
        self.present.push(v.is_some());
    }

    fn strs(&self) -> Vec<&str> {
        let mut start = 0;
        self.ends
            .iter()
            .map(|&end| {
                let s = self.text.get(start..end).unwrap_or_default();
                start = end;
                s
            })
            .collect()
    }
}

/// A component the layer was installed without reads as absent (D-133).
fn installed<T>(r: core::result::Result<Option<T>, EngineError>) -> Result<Option<T>> {
    match r {
        Err(EngineError::MissingComponent { .. }) => Ok(None),
        r => r.map_err(Error::from),
    }
}

/// The columns of a postal result, one row per code.
#[derive(Default)]
pub(crate) struct Postal {
    code: Arena,
    scheme: Arena,
    kind: Arena,
    from: Vec<u32>,
    has_from: Vec<bool>,
    to: Vec<u32>,
    has_to: Vec<bool>,
}

impl Postal {
    /// The codes' own columns; their places go in [`Places`] in the same order.
    #[cfg(feature = "postal")]
    pub(crate) fn of(codes: &[PostalCode]) -> Self {
        let mut out = Self::default();
        for c in codes {
            out.code.push(Some(c.code()));
            out.scheme.push(Some(c.scheme()));
            out.kind.push(Some(c.kind.name()));
            out.from.push(c.valid_from.unwrap_or(0));
            out.has_from.push(c.valid_from.is_some());
            out.to.push(c.valid_to.unwrap_or(0));
            out.has_to.push(c.valid_to.is_some());
        }
        out
    }
}

/// The rows of a place result, with optional per-query columns.
#[derive(Default)]
pub(crate) struct Places {
    id: Arena,
    name: Arena,
    kind: Arena,
    level: Vec<u8>,
    lat: Vec<f64>,
    lon: Vec<f64>,
    elevation: Vec<i16>,
    has_elevation: Vec<bool>,
    parent: Arena,
    tz: Arena,
    iso: Arena,
    population: Vec<u32>,
    has_population: Vec<bool>,
    population_kind: Arena,
    class: Arena,
    former: Vec<u8>,
    /// Search scores, when the query has them.
    pub(crate) score: Option<Vec<i32>>,
    /// Distances in metres and bearings in degrees, when the query has them.
    pub(crate) near: Option<(Vec<f64>, Vec<f64>)>,
    /// The codes of a postal query, one per row.
    pub(crate) postal: Option<Postal>,
    /// Each row's part in a label answer (`settlement`, `unit` or `nearest` for the label,
    /// `context` for the units around it).
    pub(crate) role: Option<Vec<&'static str>>,
    /// The ancestors' names that tell each row apart from rows of the same name, joined
    /// by `", "`; null where its own name already does.
    pub(crate) qualifier: Option<Arena>,
}

impl Places {
    /// Appends `place`, reading what the installed components hold.
    pub(crate) fn push(
        &mut self,
        engine: &Engine,
        place: &Place,
        buf: &mut [u8; NAME],
    ) -> Result<()> {
        self.id.push_fmt(Some(&place.id));
        self.name.push(installed(built!(
            "names",
            Names,
            Option<&str>,
            engine.name(place, buf)
        ))?);
        self.kind
            .push(place.kind.map(teigeodata_core::PlaceKind::name));
        self.level.push(place.admin_level);
        self.lat.push(place.point.lat_degrees());
        self.lon.push(place.point.lon_degrees());
        let e = installed(built!(
            "elevation",
            Elevation,
            Option<i16>,
            engine.elevation(place)
        ))?;
        self.elevation.push(e.unwrap_or(0));
        self.has_elevation.push(e.is_some());
        let parent = installed(built!("admin", Admin, Option<Place>, engine.parent(place)))?;
        let parent = parent.map(|p| p.id);
        self.parent.push_fmt(parent.as_ref());
        let zone = built!(
            any("timezone", "timezone-index"),
            Timezone,
            Option<Place>,
            engine.tz_of(place)
        );
        match installed(zone)? {
            Some(z) => self.tz.push(installed(built!(
                "names",
                Names,
                Option<&str>,
                engine.name(&z, buf)
            ))?),
            None => self.tz.push(None),
        }
        let iso = built!(
            "admin",
            Admin,
            Option<teigeodata_core::IsoCode>,
            engine.iso_code(place)
        );
        self.iso.push_fmt(installed(iso)?.as_ref());
        let people = installed(built!(
            "extra",
            Extra,
            Option<(u32, Option<&'static str>)>,
            engine.population(place).map(|p| p.map(|p| (
                p.people,
                p.source.map(teigeodata_engine::PopulationSource::name)
            )))
        ))?;
        self.population.push(people.map_or(0, |p| p.0));
        self.has_population.push(people.is_some());
        self.population_kind.push(people.and_then(|p| p.1));
        self.class.push(installed(engine.class(place))?);
        self.former.push(u8::from(place.is_former()));
        Ok(())
    }

    /// Every place of `places`, in order.
    pub(crate) fn of(engine: &Engine, places: impl IntoIterator<Item = Place>) -> Result<Self> {
        let mut out = Self::default();
        let mut buf = [0u8; NAME];
        for p in places {
            out.push(engine, &p, &mut buf)?;
        }
        Ok(out)
    }

    /// The blob: `id`, `name`, `kind` (dictionary), `level` (`u8`), `lat`, `lon` (`f64`),
    /// `elevation` (`i16`, nullable), `parent` (ID, nullable), `tz` and `iso` (dictionaries,
    /// nullable), `population` (`u32`, nullable) and `population_kind` (`stated` or
    /// `modelled`, nullable; D-351), `class` (dictionary, nullable: `temple`, `palace`, …;
    /// D-381), `former` (`u8`: 1 for a former admin unit, TG-22), then `score`, `meters` and `bearing` when the query set them, `role` for a label and
    /// `qualifier` for told-apart rows (D-406), and for a
    /// postal query `postal` (the code), `scheme`, `code_kind` (`area`, `part`, `post_office`,
    /// `point`), `valid_from` and `valid_to` (days since 1970-01-01, nullable).
    pub(crate) fn blob(&self) -> Result<Blob> {
        let (id, name, kind) = (self.id.strs(), self.name.strs(), self.kind.strs());
        let (parent, tz, iso) = (self.parent.strs(), self.tz.strs(), self.iso.strs());
        let (name_c, kind_c) = (Column::Utf8(&name), Column::Dict(&kind));
        let elev = Column::I16(&self.elevation);
        let (parent_c, tz_c, iso_c) =
            (Column::Utf8(&parent), Column::Dict(&tz), Column::Dict(&iso));
        let source = self.population_kind.strs();
        let (people_c, source_c) = (Column::U32(&self.population), Column::Dict(&source));
        let class = self.class.strs();
        let class_c = Column::Dict(&class);
        let mut columns = vec![
            ("id", Column::Utf8(&id)),
            ("name", Column::Nullable(&name_c, &self.name.present)),
            ("kind", Column::Nullable(&kind_c, &self.kind.present)),
            ("level", Column::U8(&self.level)),
            ("lat", Column::F64(&self.lat)),
            ("lon", Column::F64(&self.lon)),
            ("elevation", Column::Nullable(&elev, &self.has_elevation)),
            ("parent", Column::Nullable(&parent_c, &self.parent.present)),
            ("tz", Column::Nullable(&tz_c, &self.tz.present)),
            ("iso", Column::Nullable(&iso_c, &self.iso.present)),
            (
                "population",
                Column::Nullable(&people_c, &self.has_population),
            ),
            (
                "population_kind",
                Column::Nullable(&source_c, &self.population_kind.present),
            ),
            ("class", Column::Nullable(&class_c, &self.class.present)),
            ("former", Column::U8(&self.former)),
        ];
        if let Some(score) = &self.score {
            columns.push(("score", Column::I32(score)));
        }
        if let Some((meters, bearing)) = &self.near {
            columns.push(("meters", Column::F64(meters)));
            columns.push(("bearing", Column::F64(bearing)));
        }
        if let Some(role) = &self.role {
            columns.push(("role", Column::Dict(role)));
        }
        let qualifier = self.qualifier.as_ref().map(|q| (q, q.strs()));
        let qualifier_c = qualifier.as_ref().map(|(_, strs)| Column::Utf8(strs));
        if let (Some((q, _)), Some(c)) = (&qualifier, &qualifier_c) {
            columns.push(("qualifier", Column::Nullable(c, &q.present)));
        }
        let postal = self.postal.as_ref().map(|p| {
            let strs = (p.code.strs(), p.scheme.strs(), p.kind.strs());
            (p, strs)
        });
        let postal_c = postal.as_ref().map(|(p, (_, scheme, kind))| {
            (
                Column::Dict(scheme),
                Column::Dict(kind),
                Column::U32(&p.from),
                Column::U32(&p.to),
            )
        });
        if let (Some((p, (code, _, _))), Some((scheme, kind, from, to))) = (&postal, &postal_c) {
            columns.push(("postal", Column::Utf8(code)));
            columns.push(("scheme", *scheme));
            columns.push(("code_kind", *kind));
            columns.push(("valid_from", Column::Nullable(from, &p.has_from)));
            columns.push(("valid_to", Column::Nullable(to, &p.has_to)));
        }
        Blob::encode(&columns).map_err(|e| Error::new(ErrorCode::Internal, e.to_string()))
    }
}
