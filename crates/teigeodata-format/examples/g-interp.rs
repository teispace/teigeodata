//! G-INTERP (timezone-and-elevation §5.B.5): keep every k-th post of a pack's DEM, predict the
//! dropped posts bilinearly and bicubically, and report the error by slope class. `k = 0`
//! instead codes the grid at 1″ (tiles of 64 and 32) and at 2″, and prints the bytes
//! (research note `dem-tiers`). Usage: `cargo run --release -p teigeodata-format --features
//! write --example g-interp -- <pack.tgd> <k>`.
#![allow(
    clippy::print_stdout,
    reason = "a report printed for the research note"
)]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "tile indices below 64 and post counts far below 2^52"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::missing_panics_doc,
    clippy::many_single_char_names,
    reason = "a measurement tool on a local pack: a bad input or index stops it, which is wanted"
)]
use teigeodata_format::{
    Kind, Pack,
    dem::{Dem, DemScratch},
};

fn cubic(p: [f64; 4], t: f64) -> f64 {
    let (a, b, c, d) = (p[0], p[1], p[2], p[3]);
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

fn main() {
    let path = std::env::args().nth(1).expect("pack");
    let k: usize = std::env::args().nth(2).map_or(2, |s| s.parse().unwrap());
    if k == 0 {
        let bytes = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
        let pack = Pack::open(&bytes).unwrap();
        sizes(&Dem::open(&pack.section(Kind::DEM).unwrap()).unwrap());
        return;
    }
    let bytes = std::fs::read(path).unwrap();
    let pack = Pack::open(&bytes).unwrap();
    let dem = Dem::open(&pack.section(Kind::DEM).unwrap()).unwrap();
    let g = dem.grid(0).unwrap();
    let side = g.side();
    let tiles = (g.tile_rows * g.tile_cols) as usize;
    let mm = f64::from(g.step_mm) / 1000.0;
    // Post spacing in metres: 0.1″ units; Nepal near 28° N.
    let dy = f64::from(g.lat_step) / 36000.0 * 111_320.0;
    let dx = f64::from(g.lon_step) / 36000.0 * 111_320.0 * 28f64.to_radians().cos();
    let classes = [10.0, 20.0, 30.0, 45.0, 90.0];
    let mut err: Vec<Vec<(f64, f64)>> = vec![Vec::new(); classes.len()];
    let mut s = DemScratch::new();
    for t in 0..tiles {
        let Some(z) = dem.decode_tile(g.first_tile as usize + t, &mut s) else {
            continue;
        };
        let z: Vec<f64> = z.iter().map(|&v| f64::from(v) * mm).collect();
        let at = |r: usize, c: usize| z[r * side + c];
        // Coarse posts at multiples of k; predict every other post with a full 4×4 coarse stencil.
        for r in k..side.saturating_sub(2 * k) {
            for c in k..side.saturating_sub(2 * k) {
                if r % k == 0 && c % k == 0 {
                    continue;
                }
                let (r0, c0) = (r / k * k, c / k * k);
                let (tr, tc) = ((r - r0) as f64 / k as f64, (c - c0) as f64 / k as f64);
                let q = |i: isize, j: isize| {
                    at(
                        (r0 as isize + i * k as isize) as usize,
                        (c0 as isize + j * k as isize) as usize,
                    )
                };
                let bil = q(0, 0) * (1.0 - tr) * (1.0 - tc)
                    + q(0, 1) * (1.0 - tr) * tc
                    + q(1, 0) * tr * (1.0 - tc)
                    + q(1, 1) * tr * tc;
                let rows: [f64; 4] = core::array::from_fn(|i| {
                    cubic(
                        core::array::from_fn(|j| q(i as isize - 1, j as isize - 1)),
                        tc,
                    )
                });
                let bic = cubic(rows, tr);
                let truth = at(r, c);
                let gy = (at(r + 1, c) - at(r - 1, c)) / (2.0 * dy);
                let gx = (at(r, c + 1) - at(r, c - 1)) / (2.0 * dx);
                let slope = gx.hypot(gy).atan().to_degrees();
                let i = classes
                    .iter()
                    .position(|&m| slope < m)
                    .unwrap_or(classes.len() - 1);
                err[i].push(((bil - truth).abs(), (bic - truth).abs()));
            }
        }
    }
    let report = |name: &str, v: &mut Vec<(f64, f64)>| {
        if v.is_empty() {
            return;
        }
        let n = v.len() as f64;
        let rb = (v.iter().map(|e| e.0 * e.0).sum::<f64>() / n).sqrt();
        let rc = (v.iter().map(|e| e.1 * e.1).sum::<f64>() / n).sqrt();
        let mut b: Vec<f64> = v.iter().map(|e| e.0).collect();
        let mut c: Vec<f64> = v.iter().map(|e| e.1).collect();
        b.sort_by(f64::total_cmp);
        c.sort_by(f64::total_cmp);
        let p = |x: &[f64], q: f64| x[((x.len() - 1) as f64 * q) as usize];
        println!(
            "{name:>8} n={:>10}  bilinear rmse {rb:6.2} p90 {:6.2} p99 {:6.2}  bicubic rmse {rc:6.2} p90 {:6.2} p99 {:6.2}",
            v.len(),
            p(&b, 0.9),
            p(&b, 0.99),
            p(&c, 0.9),
            p(&c, 0.99)
        );
    };
    println!(
        "k = {k} ({}″ from {}″), {tiles} tile slots, side {side}",
        f64::from(g.lat_step) * k as f64 / 10.0,
        f64::from(g.lat_step) / 10.0
    );
    let names = ["<10°", "10–20°", "20–30°", "30–45°", "≥45°"];
    let mut all = Vec::new();
    for (i, v) in err.iter_mut().enumerate() {
        report(names[i], v);
        all.extend_from_slice(v);
    }
    report("all", &mut all);
}

/// Bits per sample of `dem` coded as is at side 64 and 32, and decimated by 2 at side 32.
pub fn sizes(dem: &Dem<'_>) {
    use teigeodata_format::dem::{Family, THRESHOLDS, TileOptions, encode_tile};
    let g = dem.grid(0).unwrap();
    let side = g.side();
    let fam = Family::standard();
    let o = TileOptions::default();
    let (mut b64, mut b32, mut d2, mut n64, mut n_d2) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut d3, mut n_d3) = (0usize, 0usize);
    let mut s = DemScratch::new();
    for t in 0..(g.tile_rows * g.tile_cols) as usize {
        let Some(z) = dem.decode_tile(g.first_tile as usize + t, &mut s) else {
            continue;
        };
        let z = z.to_vec();
        b64 += encode_tile(&z, 6, &fam, &THRESHOLDS, &o).unwrap().len();
        n64 += z.len();
        for (br, bc) in [(0, 0), (0, 32), (32, 0), (32, 32)] {
            let q: Vec<i32> = (0..32)
                .flat_map(|r| (0..32).map(move |c| (r, c)))
                .map(|(r, c)| z[(br + r) * side + bc + c])
                .collect();
            b32 += encode_tile(&q, 5, &fam, &THRESHOLDS, &o).unwrap().len();
        }
        let q: Vec<i32> = (0..32)
            .flat_map(|r| (0..32).map(move |c| (r, c)))
            .map(|(r, c)| z[2 * r * side + 2 * c])
            .collect();
        // 3″: the 48 × 48 posts of the tile's top left, every third, as one tile of 16.
        let q3: Vec<i32> = (0..16)
            .flat_map(|r| (0..16).map(move |c| (r, c)))
            .map(|(r, c)| z[3 * r * side + 3 * c])
            .collect();
        d3 += encode_tile(&q3, 4, &fam, &THRESHOLDS, &o).unwrap().len();
        n_d3 += q3.len();
        d2 += encode_tile(&q, 5, &fam, &THRESHOLDS, &o).unwrap().len();
        n_d2 += q.len();
    }
    let bits = |b: usize, n: usize| b as f64 * 8.0 / n as f64;
    println!("1″ side 64: {b64} B, {:.3} bits/sample", bits(b64, n64));
    println!("1″ side 32: {b32} B, {:.3} bits/sample", bits(b32, n64));
    println!(
        "2″ side 32: {d2} B, {:.3} bits/sample, {:.1}% of 1″ side 64",
        bits(d2, n_d2),
        d2 as f64 * 100.0 / b64 as f64
    );
    // Scaled to the whole grid: a ninth of the 1″ posts at the 3″ tiles' rate.
    let est3 = bits(d3, n_d3) * n64 as f64 / 9.0 / 8.0;
    println!(
        "3″ side 16: {:.3} bits/sample, about {est3:.0} B for the grid, {:.1}% of 1″ side 64",
        bits(d3, n_d3),
        est3 * 100.0 / b64 as f64
    );
}
