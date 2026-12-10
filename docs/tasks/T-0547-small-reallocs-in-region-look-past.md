---
id: T-0547
title: Small reallocs in a region look past one freed block since T-0522, 2% more instructions in json
milestone: M22
status: done
kind: feature
area: memory
---

**Found and done on 2026-12-10**, by an A/B of the bench suite before and after the day's
Windows commits (37c9282f against 14ce5963; Linux, clang, `--release`, 7 alternating runs).
`json` did 2.3% more instructions (1,706 M to 1,745 M), all in `ScopeArena`; its own
functions ran exactly the same counts. Every other program was within noise.

## Why

T-0522 made `take_spare` walk up to `SCOPE_SPARE_WALK` (8) blocks of the class below a size,
and look up to `SCOPE_SPARE_UP` classes above for a block of `SCOPE_LARGE` or more. The walk
applied to every size. `json` grows many small strings, so `realloc` asked `take_spare`
686,540 times, and most walked a class of too-small blocks before missing. The bigger
function also stopped being inlined into `realloc`, and the extra code in `realloc` (the
move to a slot) pushed `keep_spare` out of `free` as well. Before, both were inlined.

## What was done

- `take_spare` looks at the two heads alone for a block under `SCOPE_LARGE`, as before
  T-0522. A bigger block goes to `take_big_spare`, which keeps T-0522's walk and its look
  upward unchanged, so the ECS case it fixed is untouched.
- `take_spare` and `keep_spare` are `#[inline]`, so the inlining no longer depends on how
  big `realloc` and `free` happen to be.

`json` is now 1,712 M instructions; the 6 M left is T-0522's size test at the top of
`realloc`, which that task needs. Against HEAD, every program, 5 alternating runs: memory the
same within 0.2 MiB, `json` 1.4% faster, and `load_once`, `expr`, `words` and `ecs_frames`
the same instructions or fewer. `tests/run/region_stack` rule 10, T-0522's test, still
passes.

## Where the code is

| Piece | Location |
|---|---|
| The small-block lookup, inlined into `realloc` | `crates/dz_project/src/std/memory/scope_arena.dz`: `take_spare` |
| T-0522's walk for big blocks | `scope_arena.dz`: `take_big_spare`, `SCOPE_SPARE_WALK`, `SCOPE_SPARE_UP` |
| A freed block kept | `scope_arena.dz`: `keep_spare`, called from `free` |
| The A/B used | not in the repository: `tools/bench_programs.py`'s `dz_build` and `run_measured`, two `dz` binaries, alternating runs |
