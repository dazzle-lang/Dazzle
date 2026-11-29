---
id: T-0312
title: The roguelike under the sanitizers, and its memory over a frame loop
milestone: none
status: done
kind: feature
area: ownership
---

From [T-0138](T-0138-game-ten-thousand-lines-test-ties.md), 2026-11-29. Two things that
task asks of its program and that were not done in its first 2,500 lines.

**What it is.**

1. **Sanitizers.** The roguelike has no `unsafe`, played eight games without a crash, and
   has never been run under AddressSanitizer or UBSan. "It did not crash" is the only
   run-time evidence that its safe code touches no freed memory. The compiler's tie check
   had three bugs found in those 2,500 lines, all on the safe side; a sanitizer run is what
   would show one on the other side.
2. **Memory.** T-0138 asks what regions do to speed and peak memory over a whole frame
   loop. Nothing was measured. The window builds a `String` for every cell it draws, about
   2,300 a frame, which is the per-frame scratch data T-0139 and T-0120 want a real program
   for.

**Why it matters.** The first is cheap and closes a gap in what can honestly be said about
the game. The second is the evidence M22's open tasks wait on.

**Why it is this way.** The session that wrote the game stopped before either.

**What it would take.** Compiler work only, and little of it.

- `docs/testing.md`, "Checking under the sanitizers": CI's `sanitizers` job runs two ignored
  tests in `crates/dz/tests/run.rs` over every program in `tests/run`. Check that
  `roguelike_sim` is among them once [T-0311](T-0311-land-roguelike-branch-one-commit-pull.md)
  has landed, and run them here with clang++ first.
- `dz placements examples/roguelike` prints where each allocation goes and why; read it for
  the draw loop and the turn. `DZ_REGIONS=0` builds the same program with everything on the
  heap, to compare peak memory and time for a few thousand autopilot turns.
- What either finds is a task of its own.

**Where the code is**

| Piece | Where |
|---|---|
| The sanitizer runs over every `tests/run` program, `roguelike_sim` among them | `every_program_is_clean_under_sanitizers` in `crates/dz/tests/run.rs` |
| The window's loop without the window | `tests/bench_programs/roguelike_frames` |
| Heap against regions, time and peak memory | `tools/bench_regions.py roguelike_frames` |

## Done (2026-11-29)

**Sanitizers: clean.** `tests/run/roguelike_sim` under `-fsanitize=address,undefined
-fno-sanitize-recover=all` with clang++, regions on and off: its eight games, the saves
and the refused texts print `expected.txt` exactly, with no report (the binary carries the
`__asan_report` and `__ubsan_handle` hooks). CI's `sanitizers` job runs it too: the test
takes every `tests/run` program, so it needed no change. A copy of the fixture outside the
checkout does not build, since `rogue` is a relative path; run it in place.

**Memory over a frame loop.** `tests/bench_programs/roguelike_frames` plays the autopilot
through games one after another and, every turn, builds the strings the window draws
`frames` times, as `examples/roguelike/src/main.dz` does, into a checksum.
`tools/bench_regions.py` now measures it beside `astar`, `words` and `expr`. Over 2,000
turns (valgrind, clang++ `--release`; g++ the same):

| | heap only (`DZ_REGIONS=0`) | regions |
|---|---:|---:|
| heap allocations, turns alone (0 frames) | 63,463 | 4,349 |
| more for each frame drawn | 4.85 | **0** |
| bytes allocated, 4 frames a turn | 114 MB | 56 MB |
| instructions, 4 frames a turn: clang++ | 2,286 M | 2,070 M (−9.5%) |
| instructions, 4 frames a turn: g++ | 2,336 M | 2,364 M (+1.2%) |
| peak resident | 1.7–1.8 MiB | 1.7–1.8 MiB |

- **A frame allocates nothing on the heap with regions on.** The panel's formatted lines
  and the pack's go in `draw_panel`'s region; the per-cell glyph is one character, inline
  in its `String` (T-0156), so it never allocated at all. The task's "about 2,300 Strings a
  frame" are not allocations, and the autopilot's games draw about 450 glyphs a frame, the
  cells seen so far.
- **Peak memory is the same.** Both builds stay under 2 MiB: what a turn keeps is the
  world, and regions add nothing that lives between frames.
- **Time.** Wall time, median of 9 runs alternating, 20,000 turns of 4 frames: clang++ 1.090
  s against 1.263 s (0.86×), g++ 1.483 s against 1.471 s (1.01×). A later run through
  `tools/bench_regions.py` had the machine's load rise from 2 to 16, so its times (0.80×
  and 0.90×) are not comparable; the instruction counts are what to trust.
- **Why g++ gains nothing:** each glyph opens a region it never uses. Its set-up and the
  test when it ends cost about 19 instructions a glyph where g++ inlines `glyph` into
  `draw_map`, which outweighs what the panel saves. That is
  [T-0315](T-0315-scope-region-that-allocates-nothing-still.md).

For [T-0139](T-0139-frame-regions-one-region-per-pass.md): this game shows no per-frame
`malloc` for a frame region to remove, so it does not make the case for one.
