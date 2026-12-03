---
id: T-0346
title: The benchmarks build every half with functions and loops aligned to 64 bytes
milestone: M15
status: done
kind: feature
area: tooling
---

Where a hot loop lands against the processor's 64-byte fetch blocks can move a program's time
with no change to its code. The battle's Dazzle half with clang ran at 1.07× the Rust version
written as index loops in one run and 1.16× in the next, its two hot loops byte for byte the
same in both: an edit elsewhere had moved them. A benchmark that jumps by 9% with nobody's
code changing says nothing about a change that moves it by 5%.

**Measured** (2026-12-03, Ryzen, clang 19, GCC 14, rustc 1.99): every half of every program,
linked with 0, 16, 32 or 48 bytes of code before its own, which shifts all of it by that much,
each plain and with every function and loop aligned to 64 bytes. `cycles:u`, median of five:

- **Only the battle's Dazzle half with clang moved**: 580–631 M cycles, 8.6% between its best
  and worst placement. Aligned, 601–611 M, 1.7%: between the two, nearer the best.
- **Every other half of every program**, C++ and Rust included, moved by under 2.5%, which is
  about the noise of the measurement.
- **Aligning changed their times by under 1.5%**, faster or slower, but for g++'s ray tracer,
  1.5% slower, and Rust's parser, 1.6% faster.
- Aligning makes the code larger: the battle's 94 KB of code became 109 KB.

So the benchmarks align every half's optimised build, in all three languages, which pins the
battle and leaves the rest where it was. `dz build` does not: a program's own build keeps its
compiler's layout, since the padding costs instruction cache in a large program and the
benefit here is a steadier measurement, not a faster program.

## Where the code is

| What | Where |
|---|---|
| The flags per compiler family, Rust's, `--natural-layout` | `ALIGN_FLAGS`, `RUST_ALIGN`, `align_flags` in `tools/bench_programs.py` |
| How each half gets them | `dz_build` (`DZ_CFLAGS`, `DZ_LDFLAGS`), `build_cpp`, `build_rust` (`RUSTFLAGS`), same file |
| `DZ_CFLAGS` reaching the link, `DZ_LDFLAGS`, the ThinLTO cache kept per set of them | the link in `crates/dz/src/cbuild.rs` |
| The help text naming them | `crates/dz/src/main.rs` |
