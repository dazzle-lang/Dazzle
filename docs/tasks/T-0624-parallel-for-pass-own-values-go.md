---
id: T-0624
title: A parallel for pass's own values go in a region on its worker, not on the heap
milestone: none
status: done
kind: feature
area: memory
---

What a pass of a `parallel for` made in its own body went to the heap, even a list that died
with the pass (T-0604 found it), while what a function the pass called made went to the
worker's own regions. The heap was the safe choice when D-0161 was built: placement read the
pass as part of the function around it, whose regions belong to the thread that started the
loop, which a worker must not grow. But the C backend already makes the pass body a function
of its own that the worker runs, and each thread has its own region stack (`SCOPE_POOL`,
`#[thread_local]`). The user's call (2026-12-13): a pass's own values go in the worker's
regions.

## What was done (2026-12-13)

A value a pass makes and drops is placed by the rules of any loop's pass, in the region of a block inside the pass, which the worker opens as the pass starts and frees as it ends: the pass function `parallel_for` makes already lowers the body as any block, so the region is the worker's, from its own `SCOPE_POOL`. Anything kept further out keeps the heap: a region outside the loop, an outer pass's (another worker's, for a nested `parallel for`), the result, a lent container's home. `propose` wraps the old proposer and keeps only a region of the same innermost pass (`pass_block`).

The placement snapshot: two lists leave the heap for a pass's region (`tests/run/hazards_threads` line 53, `tests/run/parallel_for` line 167); two values stay on the heap with the reason that decided it (a string pushed into a lent list, `play` assigned to `g.said`). Nothing moved to the heap. `parallel_for`, `hazards_threads` and `roguelike_sim` run as expected with `--track-memory`, nothing leaked.

Measured with `tools/bench_ab.py --instructions` (Linux, clang, `--release`): every program runs the same instructions, since none makes a value in a pass's own body (`nbody`'s pass allocates nothing, and opens no region); time, peak and faults within noise. `bench_pins.py`: every row within its pin. Not measured on Windows.

| Where | |
|---|---|
| `crates/dz_flow/src/placement.rs`, `propose` and `pass_block` | what a pass may keep in a region |
| `crates/dz_c/src/lower.rs`, `parallel_for` and `open_region` | the pass function, which opens the region |
| `crates/dz_flow/tests/placement.rs`, `what_a_parallel_for_grows_is_built_in_a_shared_region` | pins it |
| `docs/spec/22-threads.md`, §22.6; `docs/spec/14-memory-and-allocators.md`, §14.6 | the rule |
