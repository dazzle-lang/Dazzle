---
id: T-1579
title: A release build with GCC links slower than in 0.5
milestone: M22
status: done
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

## Found (2027-01-01, on Windows, gcc 14.2)

`load_once`, each link by hand with the same flags, 0.5.0's objects and today's taking turns, 15 runs: median 1037 and 1133 ms, 9%
more. Most of it is no compiling: a process each for the driver, the linker's plugin, two of GCC's own, and the linker.

- **Nothing of `std` that the program does not reach is compiled.** GCC reads every function's summary and drops them: the generated code
  holds 72 functions, all reached but fourteen. Reading those summaries takes 70 ms, 50 in 0.5. `std` in an archive changed nothing, the
  profiler's tables are not there, and cutting the program in parts for GCC to compile at once is slower (1.4 to 3 s).
- **The fourteen were the run time's**: `sin`, `pow` and the others of Windows' own mathematics (T-1538), each behind a `volatile` pointer,
  which GCC keeps in every program. They are gone: 1% of the link (1131 to 1121 ms, 25 runs) and 3.3 KB of every program built so.
- **The rest is code that programs run.** 6137 instructions became 7036: a region's slower path went from 472 to 983, with the holes it uses
  again, and the parts of a thread's statics and of formatting grew. That is what made programs faster and smaller since 0.5, so it stays.

Not measured on Linux, where the fourteen never were: what is above says the rest is the same there.

## Where the code is

| What | Where |
|---|---|
| Windows' mathematics | `crates/dz_c/src/runtime/natives.c`, `DZ_WIN_CALL` |
| The flags of a release link | `crates/dz/src/cbuild.rs` |
| The profiler's tables | `crates/dz_project/src/std/profile/profile_tables.dz` |
| Which pieces a file is written with | `crates/dz_c/src/pieces.rs`, `assemble` |
