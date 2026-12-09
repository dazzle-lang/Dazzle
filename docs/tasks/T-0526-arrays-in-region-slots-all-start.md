---
id: T-0526
title: Arrays in region slots all start at one offset modulo 4 KiB, so a query over several runs 3x the cycles
milestone: M22
status: done
kind: feature
area: runtime
---

**Found on 2026-12-09** while asking why `ecs_frames` (T-0524) puts its world on the heap:
the same program with its `parallel` block run serially, so its world went to `main`'s
region, took 0.645 s, against 0.224 s with the world on the heap (`DZ_REGIONS=0`) and 0.225 s
as published. Linux, Ryzen 7 H 255, clang. Same instructions (4.6 billion), 3x the cycles
(3.07 billion against 1.07), twice the L1 misses, 3.4x the dTLB misses.

## Why

A big array in a region lives in a slot: one of the thread's eight 1 GiB ranges, each
starting on a 1 GiB boundary, the array `SCOPE_SLOT_HEADER` (64) bytes in. So every slotted
array started at the same offset modulo 4 KiB. A query walks several storages at the same
row (entities, positions, velocities, ages, healths), so its loads and stores all fell in the
same cache sets, and a load waited on a store to another array whose address matched in its
low 12 bits (4K aliasing). On the heap, glibc's arrays start wherever they land, so the
program never met it.

## What was done

Each slot's array starts `SCOPE_SLOT_STAGGER` (576 bytes, nine cache lines) further in than
the slot before's (`ScopePool::slot_start`); a pointer into a slot finds its slot by
rounding down (`ScopePool::slot_of`), where it subtracted the header before; a slot is
taken with room for the most stagger (`SCOPE_SLOT_STAGGER_MAX`). Region build of the serial
`ecs_frames`: 0.246 s. `frame_temps`, `frame_systems`, `json`, `words` and `ecs_frames` as
published: 1.00x, 5 runs, clang.

What is left of the 10% to the heap was not looked at.

## Where the code is

| Piece | Location |
|---|---|
| Where a slot's array starts, and which slot a pointer is in | `crates/dz_project/src/std/memory/scope_pool.dz`: `slot_start`, `slot_of`, `SCOPE_SLOT_STAGGER` |
| Taking, freeing and growing a slot's array | `crates/dz_project/src/std/memory/scope_arena.dz`: `new_slot`, `alloc_slot`, `free_slot`, the `grow_slot` call in `resize_in_place` |
| The test | `tests/run/region_stack`: `staggered`, "arrays in slots start apart" (false without the stagger) |
| The rule, written | `docs/memory.md`, section 4 |
