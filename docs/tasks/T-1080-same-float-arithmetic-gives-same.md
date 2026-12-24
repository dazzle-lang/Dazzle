---
id: T-1080
title: The same float arithmetic gives the same bits with every C compiler and processor
milestone: M7b
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

[GAME-02](../audit-game-2026-12-24.md#game-02), settled as D-0225. clang joins `a * b + c` into one step that
rounds once where the target has one: always on ARM, and on x86-64 with `-march=native` or `-mfma`. GCC does
not under `-std=c11`, nor `cl.exe` 17.5, the oldest that builds the generated C, nor TCC.

**Fixed**: `-ffp-contract=off` for clang, GCC and `emcc`, `/fp:precise` for `cl.exe`, before what `DZ_CFLAGS`
holds. A vendored C library keeps its own.

**Tests**: `tests/run/same_floats` hashes the bits of 120,000 `f64` and 60,000 `f32` results and of constants
the C compiler works out, one text for every compiler, system and build; CI's macOS row is ARM.
`floats_are_the_same_on_a_processor_that_fuses` runs it with `-mfma`, where clang's bits were others.

**Measured** (Windows x64, `--release`, on a machine busy with other builds, so by code first). GCC writes the
same machine code for every bench program with and without the flag. clang joins nothing on plain x86-64
either, but orders some instructions otherwise: of the programs' own code in `ecs`, `nbody` and `raytrace`
alone, and in some of `std`. `tools/bench_ab.py --all --runs 25`, medians:

| Program | before | after | |
|---|---|---|---|
| ecs | 199.5 ms | 203.1 ms | 1.018x |
| nbody | 499.3 ms | 493.0 ms | 0.988x |
| raytrace | 892.6 ms | 877.3 ms | 0.983x |

None is past the tool's marks, and peak and page faults are the same. With `DZ_CFLAGS=-mfma` on both sides,
which is what a processor that joins them loses: ecs 1.047x, nbody 1.019x, raytrace 0.996x. ARM itself has
not been measured.

## Where the code is

| What | Where |
|---|---|
| The C compiler's flags | `crates/dz/src/cbuild.rs`, `build` |
