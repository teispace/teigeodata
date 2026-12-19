//! Bytes per column of each table section of a pack, for size work. Usage: `cargo run --release
//! -p teigeodata-format --example columns -- <pack.tgd> [KIND]`.
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a report for size research on a local pack"
)]
use teigeodata_core::table::Table;
use teigeodata_format::{Pack, SectionLabel};

fn main() {
    let path = std::env::args().nth(1).expect("pack");
    let only = std::env::args().nth(2);
    let bytes = std::fs::read(path).unwrap();
    let pack = Pack::open(&bytes).unwrap();
    for s in pack.sections() {
        let label = SectionLabel(s.kind(), s.part()).to_string();
        if only.as_deref().is_some_and(|o| !label.starts_with(o)) {
            continue;
        }
        let Ok(t) = Table::parse(s.bytes()) else {
            continue;
        };
        println!("{label}: {} B", s.bytes().len());
        for id in t.ids() {
            let n = t.column_bytes(id).map_or(0, <[u8]>::len);
            println!("  column {id:>3}: {n:>10} B");
        }
    }
}
