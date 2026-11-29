---
id: T-0312
title: The roguelike under the sanitizers, and its memory over a frame loop
milestone: none
status: open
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
