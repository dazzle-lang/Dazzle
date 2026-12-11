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

The other `ecs_frames` rows did not move. This is what the change was for: the buffer is in
`run_buffered`'s region, not on the heap, so a frame makes no heap calls for it and touches
no fresh heap pages. The fresh world's peak is 1.3 MiB higher, about what the buffer's arrays
grow through. The region keeps the blocks a growing array leaves until it reuses them or
ends, where the heap hands them back at once. That reading has not been checked with
`dz placements` or a profile. The kept world, whose region already holds what the buffer
grows into, peaks 1.2 MiB lower.

## Where the code is

| Piece | Location |
|---|---|
| Whether a lend keeps what a container holds | `crates/dz_flow/src/ties/body.rs`: `lend_keeps` |
| What is lost when it does not, "lent as `&mut` once stored" | `body.rs`: `lend`, `region_store` (`regions.stored`) |
| A function value's clauses at a call | `body.rs`: `signature_at`; `crates/dz_check/src/ties.rs`: `fn_type_sig` |
| The test | `crates/dz/tests/run.rs`: `a_container_lent_through_a_function_value_keeps_its_region` |
