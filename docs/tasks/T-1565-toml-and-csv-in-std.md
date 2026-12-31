---
id: T-1565
title: TOML and CSV in `std`, with JSON's names
milestone: M12
status: done
kind: feature
area: stdlib
filed: 2026-12-29
---

Agreed 2026-12-29, after T-1564, in modules inside `std` as it is, `toml` and `csv` (D-0283): the same `read` and `write`, so one is learnt once. A row of a CSV file is a struct, by the names of its first line.

What it is: spec §14.4, r549. Neither has a reader of its own for a program's types: the text of each is first written as JSON, with where each part was, and `json`'s `DataReader` reads that. A TOML table may lie in several places, so all of it is needed first in any case.

**Chosen while it was built, and not the user's calls yet**: `csv::read<Unit>` gives a `List<Unit>`, so that one asks for the row and not for a list; both `write`s can fail; an empty cell where a number is read is an error and not the default; a date is a `String` until T-1566.

Checked against others, 2026-12-31. `toml` against the Rust crate `toml` 1.2.3, on 320,000 texts at random, two in five of them damaged: they differ on the few where the crate takes a new line between a key and its `=`, or adds to an item of `[[a]]` by `a.b = 1`, which TOML does not allow. 11,674 texts written by `toml::write` were read alike by the crate, and 20,000 of CSV, both ways, by Python's `csv`. It found two mistakes: `5e_0` was a number, and a whole number past an `i64` was rounded.

100,000 records of about 110 bytes in JSON, release build, Windows, one run: JSON written in 21 ms and read in 62, TOML in 150 and 300, CSV in 77 and 118.

## Where the code is

| What | Where |
|---|---|
| TOML's text to nodes, and those to JSON | `crates/dz_project/src/std/modules/toml/parser.dz`; numbers and dates in `words.dz` |
| JSON to TOML's text | `crates/dz_project/src/std/modules/toml/writer.dz` |
| CSV | `crates/dz_project/src/std/modules/csv/`, `reader.dz` and `write.dz` |
| what a `DataReader` reads otherwise in each | `DataForm`, in `crates/dz_project/src/std/data/` |
| tests | `tests/run/toml`, `tests/run/csv` |

## Left

- A struct in a row, `at.x` and `at.y` as two columns.
- `csv::write` of no rows writes no names either: it knows them from the first row.
