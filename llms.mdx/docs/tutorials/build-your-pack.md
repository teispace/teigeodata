# Build your own pack (/docs/tutorials/build-your-pack)

A country pack holds everything teigeodata knows about the country. Most apps need a small part of
it. Every cut below is made **at install time, by the store**, from the same signed pack: no
build of your own, and each byte you take is verified against the catalog. Nepal is the example;
its whole pack is 95.9 MB on the wire.

## 1. Choose the components [#1-choose-the-components]

Name the components you use; the store adds what they need ([the table](/docs/concepts/packs)).
Nepal, wire bytes in the catalog of `data-2026.12.17`:

| Your app | Components | Download |
|---|---|--:|
| Nearest named place to a GPS fix | `point,names` | 2.3 MB |
| A search box | `search` (with `names`, `point`) | 4.8 MB |
| Search inside words too | `substring` | 7.8 MB |
| The timezone at any point | `timezone-index` (with `tz-rules`) | 2.3 MB |
| The admin units at any point | `admin-index` (with `boundaries`) | 21.8 MB |
| Each place's height, no terrain | `elevation` | 0.8 MB |
| Terrain heights anywhere | `dem` | 47.0 MB, or less: see 4 |

```sh
tgd install np --components search,timezone-index
```

```python
store.install("np", teigeodata.InstallOptions(components="search,timezone-index"))
```

A later install adds components; nothing already installed is fetched again.

## 2. Names of some languages [#2-names-of-some-languages]

A pack keeps the names of its main languages in parts of their own. `--names en` installs the
base names and English; a language without a part of its own comes with the rest. Up to eight.

```sh
tgd install np --names en,ne
```

## 3. Outlines to a level and detail [#3-outlines-to-a-level-and-detail]

Outlines come cut by admin level (country, provinces, districts, …) and simplified to a
tolerance. Install the smallest that holds what you draw or test:

```sh
tgd install np --outlines 2@20m    # down to districts, within 20 m
```

Nepal's outlines are 6.3 MB in full; down to districts within 20 m they are 0.2 MB. `tgd catalog
--json` lists every part's size.

## 4. Terrain: whole, coarser, or only where your users are [#4-terrain-whole-coarser-or-only-where-your-users-are]

Elevation comes from a 1″ grid (about 31 m between posts). There are three ways to take it:

| Choice | What you get | Nepal |
|---|---|--:|
| `dem` | the 1″ grid of the whole country | 47.0 MB |
| a **terrain tier** | the country at 2″ or 3″ | 18.1 MB, 9.8 MB |
| **terrain cells** | the 1″ grid of one 1° × 1° cell each | 1.3 MB median, 3.6 MB at most |

A **tier** is the grid resampled to wider posts. Every release checks the error it adds over
the 1″ grid at millions of points: on Nepal, about the steepest terrain there is, 90% of heights
are within 5.9 m at 2″ and 9.3 m at 3″.

```sh
tgd install np --terrain 3          # the 3″ tier in place of the 1″ grid
```

```python
store.install_terrain("np", 30, teigeodata.InstallOptions())   # tenths of an arc second
```

**Cells** are packs of their own, named by their south-west corner: `np.dem-n27e085` holds
27–28° N, 85–86° E (Kathmandu), as precise as the country's grid. Install the cells around
your users, add more as they move, remove the ones they left:

```sh
tgd install np.dem-n27e085
tgd elevation 27.7172 85.3240      # 1301.4 m, from the cell
```

Heights come from the finest grid installed at a point: a cell or the country's 1″ grid, then a
tier, then the coarse world grid. So a 3″ tier for the whole country with 1″ cells where it
matters is a good mix. Near a cell's edge, install the neighbouring cell for the posts across
it.

## 5. A file of your own [#5-a-file-of-your-own]

To ship a file inside your app instead of installing at run time, cut one from a pack with
`tgd extract`, by components or by area:

```sh
tgd extract np.tgd --components point,names,search --out small.tgd
tgd extract np.tgd --bbox 85.2,27.6,85.5,27.8 --out kathmandu.tgd
```

## 6. Leave out the code too [#6-leave-out-the-code-too]

Each library builds without the code of components you leave out. In Rust, every component
is a feature of `teigeodata-engine`:

```toml
teigeodata-engine = { version = "1", default-features = false, features = ["mmap", "timezone-index", "tz-rules"] }
```

CI links such a build and checks that no search, names, outline or terrain code is in it. The
native library of every language has the same features (`components` is all of them, `store`
the downloader), so a Python wheel, a Node addon, the JVM library or the C library can be built
with only what your app queries:

```sh
maturin build --release --no-default-features --features search,timezone-index,tz-rules
cargo build --release -p teigeodata-ffi --no-default-features --features timezone-index,tz-rules
```

A build without a component still has every function; a query that needs the missing one
answers `MissingComponent`. The browser package ships a smaller `-lookup` build without name
search.