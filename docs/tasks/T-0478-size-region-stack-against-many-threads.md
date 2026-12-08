---
id: T-0478
title: Size the region stack against many threads
milestone: M22
status: open
kind: feature
area: memory
---

Each thread that opens a region reserves `SCOPE_STACK`, 64 GiB of address space, and 64
GiB more (`SCOPE_SLOTS` × `SCOPE_SLOT`) the first time an array must move to a slot. A
64-bit process has 128 TiB, so about 2,000 threads can hold a stack at once; past that a
thread's reservation fails and its regions take chunks from the heap (`has_stack`, T-0476),
up to 17% slower and up to 2.7 times the memory. 3,000 threads alive at once panicked before
the fallback and run now. So the size bounds no program, only how many threads are fast.

What to measure and decide, so the size is chosen and not inherited from the prototype:

- **What a smaller stack costs.** A region that outgrows its stack panics ("the region stack
  is full"); a slot outgrown fails over to the heap. 16 GiB would fit 8,000 threads; does
  any program in `tests/bench_programs` or `examples` come near 16 GiB in one thread's
  regions? (None should; `json` peaks at 171 MiB.) Make the full stack fall back to heap
  chunks instead of panicking, as a failed reservation does, whatever the size chosen.
- **What reserving costs by size**, on Linux and on Windows: time a reserve and release of
  4, 16 and 64 GiB. On Windows 8.1 and later a reservation builds no page tables and costs
  only constant bookkeeping, and is not charged against the commit limit but for a little
  per 64 KiB (Raymond Chen, "The Old New Thing", 2016-07-01; Chromium's
  `partition_address_space.cc`); before 8.1, 100 GiB reserved cost 200 MiB of page tables,
  which no supported Windows has now. No published timings by size were found.
- **What decommitting costs by range**, on Windows: the pool gives back only the pages it
  committed before a thread's reservation is kept for the next (T-0476), because on Linux
  decommitting the whole 64 GiB cost 13 µs a thread. Whether Windows' `MEM_DECOMMIT` of a
  mostly uncommitted range costs by the range or by what was committed is not published:
  time both. `DiscardVirtualMemory` keeps the commit charge but skips the zeroing a
  recommit pays; the next thread does not need zeroed memory.
- **Slots reserved on demand by count**, not 64 GiB at once: 64 slots of 1 GiB is what the
  prototype took; a program rarely has more than a few arrays in slots.

Then set `SCOPE_STACK`, `SCOPE_SLOT` and `SCOPE_SLOTS`, with the measurements in their doc
comments, and update D-0156's "What it costs" paragraph on address space.

## Where the code is

| What | Where |
|---|---|
| The sizes: `SCOPE_STACK`, `SCOPE_SLOT`, `SCOPE_SLOTS`; `commit_to`'s "stack is full" panic; `take_slot`; `has_stack` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| `pages_reserve` and the reservations kept for the next thread | `crates/dz_c/src/runtime.rs` |
| A program holding many threads at once, each with a region (write it beside `short_threads`) | `tests/bench_programs/` |
