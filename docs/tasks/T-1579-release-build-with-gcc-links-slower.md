---
id: T-1579
title: A release build with GCC links slower than in 0.5
milestone: M22
status: open
kind: bug
area: build
filed: 2026-12-30
---

Split from T-1578. The link of `dz build --release --cc gcc` compiles again everything it links
(`-flto`), so it grows with the C that `std` is, whether or not the program calls it. On
`load_once`, by one recipe on one Linux machine: 392 ms at 9ca65cae, which stands for 0.5, 429 at
`v0.6.0` and 465 at be6abe1f. With clang's ThinLTO it went only from 239 to 244 ms.

Find which of `std`'s functions GCC still compiles in the link of a program that does not reach
them, with `-ftime-report` and the map file (`-Wl,-Map`), and by linking with half of `std.c` cut
away. Likely ones are what `std` gained in between: the maths, the files, and the profiler's
tables. Then keep them out of that link, for one by leaving the profiler's out of a build without
`--profile`, if it is the profiler's.

Measure before and after on `load_once` and `json`, taking turns, with gcc and clang.

## Where the code is

| What | Where |
|---|---|
| The flags of a release link | `crates/dz/src/cbuild.rs` |
| The profiler's tables | `crates/dz_project/src/std/profile/profile_tables.dz` |
| Which pieces a file is written with | `crates/dz_c/src/pieces.rs`, `assemble` |
