---
id: T-0542
title: What a parallel block's calls return each frame goes on the heap
milestone: M22
status: open
kind: feature
area: memory
---

Agreed with the user on 2026-12-10 as the next fix after T-0539; see also T-0541, closed with
no change on 2026-12-11 (D-0163).

In the langbench ECS's `parallel` run, `snapshot` builds its two results in a block:

```dz
parallel {
    let units = scan(w.query<&Health, &Position, &Team>())
    let view = draw(w.query<&Position>(), w.read<Team>(), …, frame)
}
w.set_resource(units)
w.set_resource(view)
```

`dz placements` on it, the same calls in the block and in the serial branch:

```
src/main.dz:318:25: scan  heap: given to a call in `parallel`
src/main.dz:319:24: draw  heap: given to a call in `parallel`
src/main.dz:324:24: scan  home: where `w` lives
src/main.dz:325:24: draw  home: where `w` lives
```

`scan` runs on another thread, so the list it returns is made there, and D-0161 leaves such
results on the heap ("what would be a result … given by value to a call in `parallel` … is on
the heap, as before"). A 2 MB list rebuilt every frame on the heap takes fresh pages every
frame on Windows: the parallel run has about 147,000 page faults against the serial run's
13,600, and T-0539 measured it 4 to 5% slower once the shared region gave its old blocks back
to the heap they share. This is the T-0525 problem again, for results instead of the lent
world.

## What could change

A call in a block whose result is bound by the block (`let units = scan(…)`) and then lives
in the enclosing scope could have its result built in a region that thread may grow: the
enclosing scope's shared region (D-0161), which exists for exactly what more than one thread
allocates in, or a region of the call's own handed back whole. Which, and whether it changes
D-0161's rule, is the user's call. Measure with `tools/bench_ecs_frames.py` (whose `lent`
forms do not build their snapshot inside the block, so a form that does may be needed) and the
langbench ECS's parallel run: page faults a frame, peak memory, time.

## Where the code is

| What | Where |
|---|---|
| Where a block's call's result is placed | `crates/dz_flow/src/placement.rs` (`fate_as`, "given to a call in `parallel`") |
| The rule | spec §22.6, §22.12; D-0161 |
| The program that shows it | `langbench/ecs/dazzle/src/main.dz`, `snapshot` |
| The benchmark that should hold it | `tools/bench_ecs_frames.py`, `tests/bench_programs/ecs_frames` |
