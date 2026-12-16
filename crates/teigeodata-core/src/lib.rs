//! Core types of teigeodata, shared by the forge, the pack format and every query.
//!
//! - [`PlaceId`]: the stable 64-bit ID and its text form `tgd:<cc>/<serial>`
//!   ([ADR-0008](https://github.com/teispace/teigeodata/blob/main/docs/03-decisions/adr/ADR-0008-stable-ids.md), D-070).
//! - [`Point`]: a position on a fixed integer grid, 1e-6° ([`E6`]) for place points and 1e-7°
//!   ([`E7`]) for geometry
//!   ([ADR-0029](https://github.com/teispace/teigeodata/blob/main/docs/03-decisions/adr/ADR-0029-coordinate-grid.md)).
//! - [`PlaceKind`]: the kind of a place and its one-byte code.
//! - [`IsoCode`]: an ISO 3166-1 alpha-2 or ISO 3166-2 code, inline, packed in 28 bits (D-197).
//! - [`hilbert`]: the Hilbert index that orders the rows of every pack (spike S1).
//! - [`bitpack`]: frame-of-reference bit-packing in lane-interleaved blocks (B1); encoders with
//!   the `alloc` feature.
//! - [`bits`]: a bitmap with a rank directory, the presence of optional fields (B6, D-076).
//! - [`fsst`]: FSST string compression, the text of names (B3, D-077).
//! - [`table`]: a table of packed columns, the payload of every integer-column section (D-074).
//!
//! `no_std`, no dependencies, no panics; nothing allocates without the `alloc` feature.
//!
//! ```
//! use teigeodata_core::{E6, PlaceId, Point};
//!
//! let id: PlaceId = "tgd:np/3kq".parse()?;
//! assert_eq!(id.namespace().country(), Some(*b"np"));
//! assert_eq!(id.to_string(), "tgd:np/3kq");
//!
//! let kathmandu = Point::<E6>::from_degrees(27.7172, 85.324)?;
//! assert_eq!((kathmandu.lat(), kathmandu.lon()), (27_717_200, 85_324_000));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(test)]
extern crate std;

/// Cases for a property test: `n` natively, a thousandth (at least 4) under Miri, which runs
/// about 1,000× slower; libFuzzer covers volume (docs/06-engineering/ci.md).
#[cfg(test)]
pub(crate) const fn cases(n: usize) -> usize {
    if cfg!(miri) {
        let m = n / 1000;
        if m < 4 { 4 } else { m }
    } else {
        n
    }
}

pub mod bitpack;
pub mod bits;
pub mod class;
pub mod digit;
pub mod fsst;
mod grid;
mod hilbert;
mod id;
mod iso;
mod kind;
pub mod table;

pub use grid::{E6, E7, Grid, GridError, Point};
pub use hilbert::hilbert;
pub use id::{IdError, Namespace, PlaceId, SERIAL_MAX};
pub use iso::{IsoCode, IsoError};
pub use kind::PlaceKind;
