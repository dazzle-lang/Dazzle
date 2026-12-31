---
id: T-1614
title: A program carries only the parts of std it names
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-31
---

Every function of `std` that is not generic was checked, placed, looked through for instances and written in C for every program, whether or not anything called it. TOML and CSV (T-1565) made the C of `std` 22% longer for a program that prints one line, a small build 6 to 11 ms longer and each reload of `dz dev` 7 to 10. `std` is to grow by much more in 0.7.

Now a build leaves out the parts of `std` that no file of the program names: the modules `io`, `json`, `toml` and `csv`, and `Serialize` with what reads and writes for it, which the last three need. It goes by the words in the sources, a module by its name beside a `::`, before `std`'s own files are parsed, so no later step knows of it. Which are left out counts as flags of `std`, so all that is kept from one build to the next goes by it.

- The editor, and `dz api`, `dz doc` and `dz expand`, have all of `std`.
- Where a name is not found, which is an error, the program is analysed again with all of it, so that the error can say which name was near.
- A new part is a row of `STD_PARTS`; a test fails if something outside a part names it.

Windows, against the `dz` before T-1565, medians, each twice, the two compilers in turn: a program of one line built from clean, and 14 reloads of one of 50 modules.

| | before T-1565 | now |
|---|---|---|
| `dz build` | 171, 185 ms | 162, 165 |
| `dz build --backend c` | 204, 218 ms | 217, 200 |
| `dz build --release` | 1087, 1053 ms | 1056, 1050 |
| a reload | 349, 342 ms | 338, 334 |
| a reload that moves the lines below it | 327, 329 ms | 326, 318 |

## Where the code is

| What | Where |
|---|---|
| the parts, and which a program names | `crates/dz_project/src/lib.rs`, `STD_PARTS` and `std_parts_unused` |
| leaving them out | `crates/dz_driver/src/lib.rs`, `analyse_selecting`; the flags in `cfg.rs` |
| the second analysis | `crates/dz/src/main.rs`, `analyse_selecting_for_build` |
| tests | `crates/dz_driver/tests/std_modules.rs`, `crates/dz_project/tests/std_sources.rs`, `crates/dz/tests/dev.rs`, `crates/dz/tests/std_pieces.rs` |

## Left

The profiler, threads and the maths are in every program still. Each is named by other parts of `std`, so it takes more than a row.
