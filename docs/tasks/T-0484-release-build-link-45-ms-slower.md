---
id: T-0484
title: A release build's link is 45 ms slower since 0.4
milestone: M22
status: done
kind: bug
area: build
---

The whole suite run at `master` on 2026-12-08 (eff9d9e9, recorded in
`tests/bench_programs/history.jsonl` and `latest.json`) builds the small programs from clean
40 to 65 ms slower than 0.4's run the same morning on the same machine (`v0.4.0`, the
website's 0.4 point), with clang and g++ alike, while the C++ halves build in the same time.
Every phase `dz build --timings` reports is the same but one: **the link**, `nbody` 0.151 →
0.192 s and `frame` 0.169 → 0.214 s with clang. Run time is better in the same run (`json`
0.65 → 0.60 of the C++ half's, `expr` 0.80 → 0.74).

A release build links with link-time optimisation, which compiles the standard library and
the runtime again at the link, so what grew is likely what every program links: the region
stack's code since 0.4 (`std/memory/scope_pool.dz` and `scope_arena.dz`, T-0476 to T-0482;
the runtime's pages natives and kept reservations, `crates/dz_c/src/runtime.rs`), or another
change since the tag (14 commits touch those files). A fixed 45 ms on every program, small
or large, points at code linked whether used or not, or at something the link now does once
(a new system library, a thread-local destructor's registration).

To do:

- Find which commit since `v0.4.0` moved it: time `dz build --release` from clean of `nbody`
  (`--timings`, the link phase) at the tag, at T-0476's merge, and at `master`; bisect
  between the two that differ.
- Look at what the link compiles: the size of the LTO objects of `std` and the runtime at
  each, and `-ftime-report` (clang) or `-ftime-report` with `-flto` (gcc) on the link.
- Bring it back if the cause allows (code that need not be linked into a program that does
  not use it, or `noinline` on a cold path LTO now inlines everywhere), and measure the run
  time it costs if anything; record a run with `tools/bench_programs.py --record` after, so
  the website's point shows it.

**Found on 2026-12-14** (Linux, clang 19, GNU ld with LLVM's plugin; the machine was loaded by
another session, so the medians below are of interleaved runs and the shares matter more than
the milliseconds).

- **It grew, and keeps growing.** Clean release builds, median of 7, `v0.4.0`'s `dz` against
  `master` (b1684a53): `nbody`'s link 163 → 227 ms and `frame`'s 192 → 255 ms; every other
  phase within a few ms. The recorded history shows the climb after this task was filed too
  (`nbody` 0.336 s at eff9d9e9, 0.372 s at 9ca65cae, clang).
- **The link command is the same.** What it is given is not: the bitcode `std.o` is 175 →
  231 KB, `std.c` 476 → 641 KB; the program's own objects and the runtime's are about the same.
  Dead stripping works (437 functions in `std.o`, 123 in the binary), so what grew is what every
  program now links: `nbody`'s text 41 → 50 KB, 33 more functions.
- **Where the time goes**, from the LTO plugin's time trace (`-Wl,-plugin-opt,time-trace=…`),
  median of 5: `std.o`'s optimisation 98 → 161 ms; the runtime, the program and the instances
  are level. Inside `std.o` the new cost is the region stack, T-0476 to T-0482:
  `ScopeArena::release`, `alloc_slow`, `take_big_spare`, `alloc_slot`, `discard`,
  `Allocator::realloc` and `resize_in_place`, `ScopePool::drop`. Those functions add up to
  about 70 ms against about 22 ms for 0.4's `ScopeArena` and `TempArena`. `scope_arena.dz` is
  446 → 822 lines, `scope_pool.dz` 64 → 702, and `shared_arena.dz` is new. They stay out of
  line (each is a symbol in the binary), so it is not inlining spreading them: each link
  optimises them once again, because a release build re-optimises every module it links.

So nothing is wrong in how the link is done: the region stack costs every release link
about 50 ms of optimisation. **Accepted as that cost** (the user's call, 2026-12-14), over
keeping its slow paths out of link-time optimisation (which needs a way to mark them: a
`#[cold]` attribute or a rule in the compiler) and over a ThinLTO cache in the user's cache
(which speeds only a rebuild of the same program). Either is still there if release builds'
time comes to matter; a link that grows again with no new code in what every program links
is a new bug, not this one.

## Where the code is

| What | Where |
|---|---|
| The two runs to compare | the website's `src/data/benchmarks/2026-12-08-7956ebc.json` (0.4) and `tests/bench_programs/latest.json` (eff9d9e9) |
| The link and its flags | `crates/dz/src/` (`dz build`, `--timings`); `tools/bench_programs.py` (`MODES`, `ALIGN_FLAGS`) |
| What grew since 0.4 | the region stack, `crates/dz_project/src/std/memory/scope_arena.dz`, `scope_pool.dz`, `shared_arena.dz` |
| The link's flags and its ThinLTO cache | `thin_lto_link`, `crates/dz/src/build.rs`; the link in `crates/dz/src/cbuild.rs` |
| How it was measured | a logging `clang` wrapper given as `--cc` prints the link; `-Wl,-plugin-opt,time-trace=<file>` traces it |
