//! Boundary coder A/B (research note boundary-coder): the bytes of ARCS's vertex deltas under
//! the shipped per-block bit packing and under entropy-coded alternatives, measured on a real
//! pack. Usage: `cargo run --release -p teigeodata-format --example arcs-coder -- <pack.tgd>`.
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    reason = "a measurement tool on a local pack; values far below the casts' limits"
)]
use teigeodata_format::arcs::Arcs;
use teigeodata_format::{Kind, Pack};

const BLOCK: usize = 128;

fn zz(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn bits(v: u64) -> u32 {
    64 - v.leading_zeros()
}

/// Order-0 entropy in bits of `syms` over an alphabet of `n` symbols.
fn entropy(syms: &[usize], n: usize) -> f64 {
    let mut c = vec![0_u64; n];
    for &s in syms {
        c[s] += 1;
    }
    let t = syms.len() as f64;
    c.iter()
        .filter(|&&x| x > 0)
        .map(|&x| -(x as f64) * (x as f64 / t).log2())
        .sum()
}

/// Order-1 entropy: each symbol given the previous one of the same stream.
fn entropy1(syms: &[usize], n: usize) -> f64 {
    let mut c = vec![0_u64; n * n];
    let mut ctx = vec![0_u64; n];
    for w in syms.windows(2) {
        c[w[0] * n + w[1]] += 1;
        ctx[w[0]] += 1;
    }
    let mut h = 0.0;
    for p in 0..n {
        for s in 0..n {
            let x = c[p * n + s];
            if x > 0 {
                h -= x as f64 * (x as f64 / ctx[p] as f64).log2();
            }
        }
    }
    h
}

/// The coders' sizes in bytes of one coordinate's zigzag deltas `z`, blocked as the format.
fn sizes(z: &[u64]) -> [f64; 5] {
    // A: shipped, a width per block (a byte for it) and every value at that width.
    let packed: f64 = z
        .chunks(BLOCK)
        .map(|b| 8.0 + b.len() as f64 * f64::from(b.iter().map(|&v| bits(v)).max().unwrap_or(0)))
        .sum();
    // B: Rice per block with its best k (5 bits for k).
    let rice: f64 = z
        .chunks(BLOCK)
        .map(|b| {
            (0_u32..32)
                .map(|k| {
                    5.0 + b
                        .iter()
                        .map(|&v| ((v >> k) + 1 + u64::from(k)) as f64)
                        .sum::<f64>()
                })
                .fold(f64::INFINITY, f64::min)
        })
        .sum();
    // C: an adaptive entropy coder over the bit length (its bucket), the bits below the top
    // one raw: order 0, then order 1 on the previous bucket.
    let buckets: Vec<usize> = z.iter().map(|&v| bits(v) as usize).collect();
    let raw: f64 = buckets.iter().map(|&b| b.saturating_sub(1) as f64).sum();
    let c0 = entropy(&buckets, 65) + raw;
    let c1 = entropy1(&buckets, 65) + raw;
    // D: the full value's order-0 entropy, a lower bound for any static per-value model.
    let mut sorted = z.to_vec();
    sorted.sort_unstable();
    let mut h = 0.0;
    let t = z.len() as f64;
    for run in sorted.chunk_by(|a, b| a == b) {
        let x = run.len() as f64;
        h -= x * (x / t).log2();
    }
    [packed / 8.0, rice / 8.0, c0 / 8.0, c1 / 8.0, h / 8.0]
}

fn main() {
    let path = std::env::args().nth(1).expect("pack");
    let bytes = std::fs::read(path).unwrap();
    let pack = Pack::open(&bytes).unwrap();
    let arcs = Arcs::open(&pack.section(Kind::ARCS).unwrap()).unwrap();
    let (mut zx, mut zy, mut ddx, mut ddy) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut a = 0;
    while arcs.range(a).is_some() {
        let k = 10_i64.pow(arcs.scale(a));
        let pts: Vec<(i64, i64)> = arcs
            .points(a, false, 0)
            .map(|p| (i64::from(p.lon()), i64::from(p.lat())))
            .collect();
        let (mut px, mut py) = (0_i64, 0_i64);
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 {
                zx.push(0);
                zy.push(0);
                ddx.push(0);
                ddy.push(0);
                continue;
            }
            let (dx, dy) = ((x - pts[i - 1].0) / k, (y - pts[i - 1].1) / k);
            zx.push(zz(dx));
            zy.push(zz(dy));
            // Second order: the delta's change from the previous one.
            ddx.push(zz(dx - px));
            ddy.push(zz(dy - py));
            (px, py) = (dx, dy);
        }
        a += 1;
    }
    let names = [
        "A packed per block (shipped)",
        "B Rice per block",
        "C entropy of bit length, order 0",
        "C' entropy of bit length, order 1",
        "D entropy of the value, order 0 (bound)",
    ];
    println!("{a} arcs, {} vertices", zx.len());
    for (label, (x, y)) in [("deltas", (&zx, &zy)), ("deltas of deltas", (&ddx, &ddy))] {
        let (sx, sy) = (sizes(x), sizes(y));
        println!("{label}:");
        for i in 0..5 {
            println!(
                "  {:<42} {:>10.0} B  ({:.3} B/vertex)",
                names[i],
                sx[i] + sy[i],
                (sx[i] + sy[i]) / zx.len() as f64
            );
        }
    }
}
