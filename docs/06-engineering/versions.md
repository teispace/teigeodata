---
title: "Versions register"
status: living
updated: 2026-11-15
---

# Versions register

Every pinned tool, toolchain and major dependency, with when it was checked. Check live
(registries and release notes) and record here; review monthly.

| Thing | Version | Checked | Source | Recheck |
|---|---|---|---|---|
| Rust toolchain (stable) | 1.99.1 | 2026-11-06 | `rustc --version` | 2026-12-06 |
| Rust edition | 2024 | 2026-11-06 | Rust reference | — |
| Node.js (site, Node binding) | 26.13.0 | 2026-11-06 | `node --version` | 2026-12-06 |
| pnpm | 12.16.1 | 2026-11-06 | `pnpm --version` | 2026-12-06 |
| age (key vault, D-383) | 1.3.2 | 2026-11-23 | `age --version` (Homebrew); CI uses Ubuntu's `age` package | 2027-05-23 |
| Contributor Covenant | 3.0 | 2026-11-06 | EthicalSource repository | 2027-05-06 |
| DCO | 1.1 | 2026-11-06 | developercertificate.org | — |
| napi / napi-derive / napi-build (napi-rs) | 3.16.2 / 3.7.1 / 2.6.0 | 2026-11-14 | crates.io | 2026-12-14 |
| @napi-rs/cli | 3.10.12 | 2026-11-14 | npm | 2026-12-06 |
| wasm-bindgen (crate pinned `=`, CLI the same) | 0.2.130 | 2026-11-14 | crates.io | 2026-12-06 |
| binaryen (wasm-opt) | version_133 | 2026-11-14 | GitHub releases (CI checks its SHA-256) | 2026-12-06 |
| js-sys | 0.3.107 | 2026-11-14 | crates.io | 2026-12-14 |
| twiggy (WebAssembly size profiles) | 0.8.0 | 2026-11-14 | crates.io | 2027-02-14 |
| axum (servers, D-309) | 0.8.9 | 2026-11-15 | crates.io | 2026-12-15 |
| hyper / hyper-util | 1.12.0 / 0.1.21 | 2026-11-15 | crates.io | 2026-12-15 |
| tokio | 1.54.1 | 2026-11-15 | crates.io | 2026-12-15 |
| tower-http | 0.7.1 | 2026-11-15 | crates.io | 2026-12-15 |
| tower (server tests, `util`) | 0.5.3 | 2026-11-15 | crates.io | 2026-12-15 |
| rustc-demangle (xtask profile) | 0.1.28 | 2026-11-15 | crates.io | 2027-02-15 |
| Instruments / `xctrace` (profiles, D-338) | 27.2 (27B52) | 2026-11-15 | `xctrace version` | with Xcode |
| rmcp (MCP 2026-07-28, pin `=`) | 3.10.0 | 2026-11-15 | crates.io, GitHub releases | weekly |
| getrandom (MCP cursor key) | 0.4.3 | 2026-11-15 | crates.io | 2026-12-15 |
| oha (load generator) | 1.17.0 | 2026-11-15 | crates.io | 2027-02-15 |
| Playwright (browser parity, `bindings/wasm/test`) | 1.65.1 | 2026-11-14 | npm | 2026-12-14 |
| Miniflare (workerd parity, `bindings/wasm/test`) | 4.20260730.0 | 2026-11-14 | npm | 2026-12-14 |
| Bun (WebAssembly parity in CI) | 1.4.4 | 2026-11-14 | GitHub releases | 2026-12-14 |
| Deno (WebAssembly parity in CI) | 2.9.8 | 2026-11-14 | GitHub releases | 2026-12-14 |
| PyO3 | 0.30.1 | 2026-11-14 | crates.io | 2026-12-14 |
| maturin | 1.16.0 | 2026-11-14 | PyPI | 2026-12-06 |
| cibuildwheel | 4.3.5 | 2026-11-14 | PyPI | 2026-12-06 |
| cargo-cyclonedx (release SBOMs) | 0.5.10 | 2026-11-14 | GitHub releases | 2027-02-14 |
| actions/attest-build-provenance / attest-sbom | v4.2.2 / v4.1.0 | 2026-11-14 | GitHub releases | 2027-02-14 |
| rust-lang/crates-io-auth-action | v1.0.6 | 2026-11-15 | GitHub tags | 2027-02-15 |
| pypa/gh-action-pypi-publish | v1.14.3 | 2026-11-15 | GitHub tags | 2027-02-15 |
| twine (release check) | 7.0.0 | 2026-11-15 | PyPI | 2027-02-15 |
| npm CLI (trusted publishing needs 11.5.1+) | 12.2.2 | 2026-11-15 | npm | 2027-02-15 |
| md-5 / sha1 (Maven checksums) | 0.11.0 / 0.11.0 | 2026-11-15 | crates.io | 2027-02-15 |
| jni (crate) | 0.22.4 | 2026-11-14 | crates.io | 2026-12-07 |
| cargo-ndk | 4.1.2 | 2026-11-14 | crates.io | 2026-12-06 |
| Android NDK | r30 | 2026-11-06 | developer.android.com | 2026-12-06 |
| cbindgen (header cross-check) | 0.29.4 | 2026-11-14 | crates.io | 2026-12-07 |
| syn / proc-macro2 (IDL extractor) | 3.0.10 / 1.0.107 | 2026-11-14 | crates.io | 2026-12-14 |
| minijinja (binding templates) | 3.1.0 | 2026-11-14 | crates.io | 2026-12-14 |
| zerocopy (pack views, `derive`) | 0.8.63 | 2026-11-07 | crates.io | 2026-12-07 |
| blake3 (section and head hashes, no default features) | 1.8.7 | 2026-11-07 | crates.io | 2026-12-07 |
| ed25519-dalek (pack signatures, no default features) | 3.0.0 | 2026-11-07 | crates.io | 2026-12-07 |
| ruzstd (BLOBS decoding, feature `zstd`, no default features) | 0.9.1 | 2026-11-07 | crates.io | 2026-12-07 |
| libm (PLACE_INDEX haversine, feature `spatial`; the names crate's transliteration model; no default features) | 0.2.16 | 2026-11-07 | crates.io | 2026-12-07 |
| zstd (C zstd 1.5.7 via `zstd-sys` 2.1.2; BLOBS compression in tests, benches and the forge) | 0.14.3 | 2026-11-07 | crates.io | 2026-12-07 |
| ruzstd (transport frame decoding in `teigeodata-sync`, feature `zstd`) | 0.9.1 | 2026-11-09 | crates.io | 2026-12-09 |
| zeekstd (seekable-format oracle, dev-dependency of `teigeodata-sync` only; over `zstd-safe` 8.2.0) | 0.6.3 | 2026-11-09 | crates.io | 2026-12-09 |
| zstd seekable format (`contrib/seekable_format`, facebook/zstd) | 0.1.0 | 2026-11-09 | the spec on GitHub | 2027-02-09 |
| criterion (wall-clock benchmarks, `cargo_bench_support` only) | 0.8.2 | 2026-11-07 | crates.io | 2026-12-07 |
| bitpacking (B1 rival, dev-dependency of `teigeodata-bench` only) | 0.9.3 | 2026-11-07 | crates.io | 2026-12-07 |
| geo-index (B8 rival, flatbush with f64 boxes; dev-dependency of `teigeodata-bench` only) | 0.4.0 | 2026-11-07 | crates.io | 2026-12-07 |
| rstar (B8 rival, R*-tree; dev-dependency of `teigeodata-bench` only) | 0.14.0 | 2026-11-07 | crates.io | 2026-12-07 |
| jiff (TZ_RULES differential oracle, `default-features = false`, `std`; dev-dependency of `teigeodata-format` only, D-196) | 0.2.42 | 2026-11-11 | crates.io | 2026-12-11 |
| tzcode (zic for TZ_RULES, built by the forge; pinned in `data/sources.lock`) | 2026f | 2026-11-11 | data.iana.org | with tzdb |
| tzf-rs (B9 rival, `default-features = false`; dev-dependency of `teigeodata-bench` only) | 2.3.0 | 2026-11-07 | crates.io | 2026-12-07 |
| tzf-dist `full.tzb` (B9 rival data, release asset `v0.0.2026-f`, SHA-256 `75513a16…35d8a3`) | 2026f | 2026-11-07 | GitHub release of ringsaturn/tzf-dist | 2026-12-07 |
| serde, serde_json (B9 example reads the tbb GeoJSON in `teigeodata-bench`; `serde_json` with `alloc` only in `teigeodata-sync`'s `trust` feature) | 1.0.229, 1.0.154 | 2026-11-07 | crates.io | 2026-12-07 |
| Dart `ffi` package | 2.2.0 | 2026-11-07 | pub.dev | 2026-12-07 |
| Java (JVM binding, CI) | 25 (Temurin) | 2026-11-07 | `java --version` | 2026-12-07 |
| Swift (SwiftPM, local) | 6.4.2 | 2026-11-07 | `swift --version` | 2026-12-07 |
| Python (local) | 3.15.2 | 2026-11-07 | `python3 --version` | 2026-12-07 |
| python-tuf, securesystemslib (`tools/tuf-oracle`, the TUF differential, D-161) | 7.0.1, 1.6.0 | 2026-11-10 | PyPI | 2026-12-10 |
| python-jsonschema (`tools/tuf-oracle`, the catalog schema, D-160) | 4.26.0 | 2026-11-10 | PyPI | 2026-12-10 |
| taiki-e/install-action / setup-java / setup-dart / setup-go / setup-dotnet | v2.90.2 / v6.2.0 / v1.8.1 / v7.0.0 / v6.1.0 | 2026-11-07 (setup-go, setup-dotnet 2026-11-14) | GitHub | 2026-12-07 |
| Flutter / Dart | 3.47.9 / 3.13.7 | 2026-11-06 | flutter.dev | 2026-12-06 |
| native_toolchain_rust | 1.0.7 | 2026-11-14 | pub.dev | 2026-12-06 |
| rmcp (MCP Rust SDK) | 3.10.0 | 2026-11-14 | crates.io | 2026-12-14 |
| MCP protocol | 2026-07-28 (fallback 2025-11-25) | 2026-11-06 | modelcontextprotocol.io | 2027-01-06 |
| purego (Go) | 0.11.3 | 2026-11-14 | pkg.go.dev | 2026-12-06 |
| GitHub actions/checkout | v7.0.1 | 2026-11-06 | GitHub | 2026-12-06 |
| Swatinem/rust-cache | v2.9.3 | 2026-11-06 | GitHub | 2026-12-06 |
| GitHub actions/cache | v6.1.0 | 2026-11-07 | GitHub | 2026-12-07 |
| GitHub actions/upload-artifact | v7.0.2 | 2026-11-07 | GitHub | 2026-12-07 |
| cargo-fuzz | 0.13.2 | 2026-11-07 | crates.io | 2026-12-07 |
| cargo-nextest (nightly Miri) | 0.9.151 | 2026-11-09 | GitHub releases | 2026-12-09 |
| libfuzzer-sys | 0.4.13 | 2026-11-07 | crates.io | 2026-12-07 |
| Rust nightly (cargo-fuzz, Miri; unpinned in CI, latest each night) | 1.101.0-nightly 2026-10-20 locally | 2026-11-07 | `rustc +nightly --version` | 2026-12-07 |
| cargo-deny (action / local) | v2.1.1 / 0.20.2 | 2026-11-06 | GitHub / Homebrew | 2026-12-06 |
| typos | v1.52.0 | 2026-11-06 | GitHub | 2026-12-06 |
| criterion | 0.8.2 | 2026-11-06 | crates.io | 2026-12-06 |
| gungraun and gungraun-runner (the `counts` CI gate; the versions must match) | 0.20.0 | 2026-11-07 | crates.io | 2026-12-07 |
| tango-bench | 0.9.0 | 2026-11-06 | crates.io | 2026-12-06 |
| hyperfine | 2.0.0 | 2026-11-06 | GitHub releases | 2026-12-06 |
| Google Benchmark | 1.10.0 | 2026-11-06 | GitHub releases | 2026-12-06 |
| pyperf | 2.10.0 | 2026-11-06 | PyPI | 2026-12-06 |
| mitata | 1.0.34 | 2026-11-06 | npm | 2026-12-06 |
| Playwright | 1.65.0 | 2026-11-06 | npm | 2026-12-06 |
| JMH | 1.37 | 2026-11-06 | Maven Central | 2026-12-06 |
| androidx.benchmark | 1.5.0 | 2026-11-06 | Google Maven | 2026-12-06 |
| package-benchmark (Swift) | 1.38.1 | 2026-11-06 | GitHub releases | 2026-12-06 |
| BenchmarkDotNet | 0.15.8 | 2026-11-06 | NuGet | 2026-12-06 |
| benchmark_harness (Dart) | 2.4.0 | 2026-11-06 | pub.dev | 2026-12-06 |
| Go | 1.27.4 (module floor 1.26, also tested: 1.26.11) | 2026-11-14 | go.dev/dl JSON | 2026-12-14 |
| .NET SDK | 11.0.100 (builds), target `net10.0` (LTS, runtime 10.0.15; SDK 10.0.404 in Alpine) | 2026-11-14 | releases-index.json | 2026-12-14 |
| osmpbf | 0.3.8 | 2026-11-06 | crates.io | 2026-12-06 |
| parquet / arrow | 60.2 (RUSTSEC-2026-0595 fixed; the forge only reads, never writes encrypted Parquet) | 2026-11-24 | crates.io | 2026-12-24 |
| geoarrow / geoparquet | 0.10 | 2026-11-06 | crates.io | 2026-12-06 |
| i_overlay (forge: `topo::pov`, `i64` engine, D-150) | 9.1.0 | 2026-11-10 | crates.io | 2026-12-10 |
| geo | 0.33 | 2026-11-06 | crates.io | 2026-12-06 |
| tiff | 0.11.3 | 2026-11-06 | crates.io | 2026-12-06 |
| duckdb (QA only) | 1.20000.1 (DuckDB 2.0) | 2026-11-06 | crates.io | 2026-12-06 |
| ed25519-dalek | 3.0 | 2026-11-06 | crates.io | 2026-12-06 |
| blake3 | 1.8 | 2026-11-06 | crates.io | 2026-12-06 |
| ureq (`teigeodata-sync` feature `http`, D-168; `rustls-no-provider`, D-405) | 3.6.0 | 2026-12-16 | crates.io | 2027-01-16 |
| rustls (`teigeodata-sync` feature `http`, `ring` provider only, D-405) | 0.23.49 | 2026-12-16 | crates.io | 2027-01-16 |
| clap (`tgd`, derive, D-178) | 4.6.7 | 2026-11-11 | crates.io | 2026-12-11 |
| clap_complete (`tgd completions`, 4.9e) | 4.6.11 | 2026-11-11 | crates.io | 2026-12-11 |
| tough (`tools/tough-oracle`, the TUF differential, D-165) | 0.24.0 | 2026-11-10 | crates.io | 2026-12-10 |
| `tools/competitive` (suite C, D-340): ureq, serde_json, tzf-rs | 3.5.2, 1.0.154, 2.3.0 | 2026-11-15 | crates.io | 2026-12-15 |
| Nominatim (suite C rival; image `mediagis/nominatim:5.3` by digest) | 5.3.3 | 2026-11-15 | Docker Hub (tag updated 2026-10-26) | 2026-12-15 |
| Photon (suite C rival; jar by SHA-256; Java 21) | 1.3.0 | 2026-11-15 | GitHub releases | 2026-12-15 |
| serde-saphyr (xtask YAML) | 2.1.1 | 2026-11-06 | crates.io (serde_yaml is deprecated) | 2026-12-06 |
| fst (search spike; own automaton, not its Levenshtein DFA) | 0.4.7 | 2026-11-06 | crates.io (last release 2021-06-06) | 2026-12-06 |
| calamine (COD-AB workbooks, spikes) | 0.38.0 | 2026-11-06 | crates.io | 2026-12-06 |
| unicode-script | 0.5.9 | 2026-11-06 | crates.io | 2026-12-06 |
| unicode-normalization | 0.1.26 | 2026-11-06 | crates.io | 2026-12-06 |
| sha2 (forge fetch; TUF hashes in `teigeodata-sync`'s `trust` feature, no default features) | 0.11.1 | 2026-11-06 | crates.io | 2026-12-06 |
| bytes (forge: in-memory Parquet) | 1.12.1 | 2026-11-07 | crates.io | 2026-12-07 |
| SlideRule server (ATL08 reference, S6) | v5.8.0 | 2026-11-07 | `/source/version` | 2026-12-07 |
| GeographicLib geoid grid egm2008-5 | 2009-08-29 | 2026-11-07 | SourceForge `geoids-distrib` | 2027-11-07 |
| toml (lock files) | 1.2.1 | 2026-11-06 | crates.io | 2026-12-06 |
| zip (forge readers; releases almost daily) | 9.4.1 | 2026-11-06 | crates.io | 2026-12-06 |
| arrow-array / arrow-schema (forge) | 60.2.0 | 2026-11-24 | crates.io | 2026-12-24 |
| QLever (Wikidata endpoint, moved to qlever.dev) | service | 2026-11-06 | qlever.dev | 2026-12-06 |
| TUF specification | 1.0.37 | 2026-11-06 | theupdateframework.github.io | 2027-02-06 |
| memmap2 (engine, mapped packs) | 0.9.12 | 2026-11-09 | crates.io | 2026-12-09 |
| arc-swap (engine `Shared`, D-141) | 1.9.4 | 2026-11-09 | crates.io | 2026-12-09 |

Libraries chosen in Phase 0 research are added here when adopted.
