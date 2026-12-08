---
id: T-0483
title: The runtime's memory, in one document
milestone: M22
status: done
kind: feature
area: memory
---

Where a Dazzle program's memory comes from at run time is now spread over D-0156, the T-0476
study (a long record of everything tried), T-0477 to T-0482, `docs/log/m22-placement.md`
and the comments in `std/memory`. A session that changes any of it has to read all of that
to learn what holds today, and the study mixes what was kept with what was set aside.

Write `docs/memory.md`, as `docs/soundness-ties.md` is for ties: the structure as it is, in
one place, for whoever works on the compiler and runtime (not the user of the language: that
is spec §14 and the website). One section per part, each saying what it does, why (one line
and a pointer to the decision or measurement), its constants and why they are those values,
and which test pins it:

1. The parts and who owns what: `Allocators::Global` (the C heap, spec §14.2); regions
   (spec §14.6) on the thread's region stack; the checking build; what is not in a region.
2. The region stack: reservation, commit a MiB at a time, segments and their header words,
   the top coming down as regions end (LIFO because they are scopes).
3. What it keeps: sites, the first ending of a one-off, the recurring peak, the decay
   (`SCOPE_DECAY`), the margin above the top after a trim (`SCOPE_MARGIN`).
4. Slots: which arrays go there and why, how they grow, what a slot given back keeps.
5. Holes and the discard of a one-off region's big holes (`SCOPE_DISCARD`).
6. Threads: the stack reserved on a thread's first region and given back as it ends,
   threads Dazzle did not start, the runtime's kept reservations (`DZ_PAGES_CACHED`).
7. The fallbacks to heap chunks: a reservation that fails, a stack that fills, the checking
   build; how a region holding both kinds is released (`ScopePool::holds`).
8. Per system: Windows (`VirtualAlloc`, `DiscardVirtualMemory`, the `SRWLOCK`, TLS cost),
   Linux (`mmap`, the small-page prefix), macOS (T-0482), targets without a stack (T-0479).
9. The costs it trades: peak memory where a region recurs against the faults saved; the
   address space; the open Windows numbers (T-0480).
10. Invariants a change must keep, and the tests that hold them: the run corpus's
    `region_stack`, `foreign_thread_regions`, `region_arena`, `regions_change_nothing`,
    `regions_run_without_their_stack`, the sanitizer runs.

Every number cited comes from D-0156, T-0476, T-0478 or the code, with the source named;
nothing measured anew. Short: a page or three, not a second study. Then add it to the
documents list in `CLAUDE.md` and point `docs/testing.md` and the `std/memory` files' top
comments at it.

## Where the code is

| What | Where |
|---|---|
| The stack, retention, slots, fallback | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A region on the stack or on heap chunks | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The checking build | `crates/dz_project/src/std/memory/checking.dz` |
| The pages natives, the kept reservations | `crates/dz_c/src/runtime.rs` |
| The decision and the study | `docs/decisions/D-0156-where-region-memory-comes-from.md`, `docs/tasks/T-0476-should-regions-keep-arrays-growing-hashmap.md`, `docs/tasks/T-0478-size-region-stack-against-many-threads.md` |
| The model to follow | `docs/soundness-ties.md` |
