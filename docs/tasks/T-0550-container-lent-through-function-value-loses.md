---
id: T-0550
title: A container lent through a function value loses what was stored into it to the heap
milestone: M22
status: done
kind: feature
area: memory
---

**Found and done on 2026-12-10**, by `dz placements --heap` (T-0548) on `ecs_frames`' command-buffer
form (T-0549): its buffer was on the heap, "lent as `&mut` once stored".

## What was wrong

A container lent `&mut` to a call may have what was stored into it taken out where the walk
cannot see, so the region check counts it lost, unless the call's clauses say all that can
leave (T-0145, D-0097: `lend_keeps`). That needs the callee's clauses, and `lend_keeps` gave up
on any call through a function value, with the comment "a function value has none yet". That
was written on 2026-11-11. A day later r120 gave function types their `sends` and `in` clauses,
held to every function a value may hold (DZ0584, DZ0572), and the call already follows them
as a direct call's (`signature_at`, `region_clauses`). Only `lend_keeps` was left behind.

In `ecs_frames`, `apply` hands what the buffer holds to the world (`sends cmds to w`), so the
buffer's memory counts as stored in the world; the next pass lends the world to a system called
through the stored list, and the buffer went to the heap. The same calls by name kept it in
`run_buffered`'s region.

## What was done

`lend_keeps` reads a function value's clauses off its type, as `signature_at` does: a lend
keeps what it holds when the type's clauses are known and the argument is one of its
parameters. A pointer to a C function, whose clauses are unknown (`FnKills::Unknown`), still
counts as losing it.

The test: `a_container_lent_through_a_function_value_keeps_its_region` in
`crates/dz/tests/run.rs`, which runs `dz placements` on `ecs_frames` and holds the buffered
form's world, buffer and lists to `run_buffered`'s region. A small program in the same shape
(a container that another's `sends` fills, lent through a value from a list) did not reproduce
the refusal before the change, with or without nested loops, a constructor or a method's
`sends`; what else `ecs_frames` does that makes the pair stored was not found, so the test is
on the program that showed it.

## Measured on Windows, 2026-12-11

This landed before `tools/bench_ab.py` (T-0553), so it was not measured when committed. It
turned up when every commit from `c17192dc` to `b6cb22b9` was run on Windows (i5-13500, clang
21.1, `--release`). There, the `ecs_frames` buffered rows were the only change: neither
`nbody`'s 1.088x in the first run (0.998x over 11) nor any other program changed. The base
was moved to this commit's parent (`2bc2ec22~1`), where the change shows, and to this
commit, where it does not, so the change is this commit's alone:

| `ecs_frames` | ms before | ms after | MiB before | MiB after | faults before | faults after |
|---|---|---|---|---|---|---|
| fresh buffered | 292.7 | 275.1 (0.940x) | 14.3 | 15.7 | 107,749 | 87,317 |
| kept buffered | 221.6 | 222.2 | 14.4 | 13.2 | 3,840 | 3,492 |

The other `ecs_frames` rows did not move. `dz placements` on `ecs_frames`, by the builds at
this commit's parent and at this commit, differs in one line, as intended: `main.dz:385`'s
`Commands{…}` goes from "heap: lent as `&mut` once stored" to "region: `run_buffered`".

So a frame of the buffered form makes no heap calls for the buffer's lists: 6% faster, and
20,000 fewer faults over 200 frames, 100 a frame. In the fresh form, `snapshot_buffered`
builds a new `seen` list every frame, 60,000 `Seen`s of 20 bytes each, grown by `push`. That
is 65,536 entries, 1.25 MiB, when full, which is about the 1.3 MiB the peak rose: the region
holds one more such list at a time than the heap did. Which one was not followed. The kept form
refills last frame's lists and frees none. It peaks 1.2 MiB lower, since its lists are now in
the region that holds the world rather than beside it on the heap. Both rows are what the
change is for, so neither is a regression.

The fresh form still faults 437 pages a frame in the region, where the lent and alone forms
fault 2 or 3 more than their kept forms: the region does not reuse what the dropped list
held. That was there before this change (540 a frame) and is not the heap, the discard or
the decay: T-0564.

## Where the code is

| Piece | Location |
|---|---|
| Whether a lend keeps what a container holds | `crates/dz_flow/src/ties/body.rs`: `lend_keeps` |
| What is lost when it does not, "lent as `&mut` once stored" | `body.rs`: `lend`, `region_store` (`regions.stored`) |
| A function value's clauses at a call | `body.rs`: `signature_at`; `crates/dz_check/src/ties.rs`: `fn_type_sig` |
| The test | `crates/dz/tests/run.rs`: `a_container_lent_through_a_function_value_keeps_its_region` |
