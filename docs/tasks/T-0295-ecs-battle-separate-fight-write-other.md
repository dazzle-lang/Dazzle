---
id: T-0295
title: The ECS battle's separate and fight write other units, so no parallel for can take them
milestone: M19
status: open
kind: design
area: concurrency
---

**Measured on 2026-11-29.** With `movement` alone in a `parallel for`
([T-0294](T-0294-system-that-splits-its-loop-cannot.md)), the battle is no faster: 120 ms
serial against 125 ms at 600 units and 100 steps (clang++, 16 cores), 4.02 s against 4.09 s
at 8000 units and 20 steps; g++ the same way. The time is in `separate` and `fight`, which
are quadratic, and each writes a component of a unit other than its pass's own: `separate`
pushes both units of a pair apart, `fight` takes health from its target. D-0096 found this
(its hole 4) and set per-pass output aside on 2026-11-18.

So the proof's "splits its systems' loops across cores" is met in letter by `movement` and
gains nothing.

## What could be done, for the user to decide

1. **Per-pass output** (D-0096, hole 4): each worker writes what it would do to others into
   memory of its own (a list of hits), merged after the loop. A language or `std` design,
   not written yet. It keeps the battle's rules, but the order of merged writes must be
   fixed, since `separate` adds `f32`s and the three halves compare checksums.
2. **Rewrite the two systems** so a pass writes only its own unit: `separate` reads every
   position and sums its own push, and `fight` collects `(target, damage)` first. That
   computes each pair twice, and changes float summation order, so the C++ and Rust halves
   must change the same way.
3. **Leave the battle as it is** and change M19's criterion to what `movement` shows.

The benchmark compares Dazzle with C++ and Rust. A Dazzle half on 16 cores beside serial
halves is not that comparison, so the parallel run may want to be a flag or a program of its
own.

## Where the code is

| Piece | Location |
|---|---|
| The systems | `tests/bench_programs/ecs/src/main.dz` (`separate`, `fight`); `main.cpp` and `rust/src` beside it |
| The criterion | `docs/spec/19-roadmap.md`, M19's row |
