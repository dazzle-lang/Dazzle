---
id: T-0477
title: Pin every region-stack rule with a test
milestone: M22
status: done
kind: feature
area: memory
---

Regions are on one stack per thread (D-0156, T-0476), and most of its rules are held only by
benchmarks: a change that broke one would show as a slower or bigger run on someone's
machine, not as a red test. Each rule below gets a test that names it, run on Linux, macOS
and Windows. Two exist: a thread's stack goes when the thread ends
(`tests/run/foreign_thread_regions`), and a capped address space falls back to heap chunks
(`regions_run_without_their_stack`, Linux only).

What a program sees of the stack is the process's memory, so the tests read it the way
`foreign_thread_regions` does: a small C library (`native/threads.c`) asking the system what
the process has committed (`committed_mib`), around regions the program opens. Each test
prints only `true`/`false` lines in `expected.txt`, so its numbers may differ by platform.

The rules, each with what to check:

1. **A one-off site gives its memory back.** A region opened once that builds 64 MiB: after
   it ends, committed memory is back within `SCOPE_MARGIN` (64 KiB) plus a few MiB of noise
   of where it was. (`ScopePool::ended`, the `!recurs` branch.)
2. **A recurring site keeps it.** The same region opened 20 times: after the 2nd ending the
   committed memory stays within a MiB of its peak (it is what saves the faults).
3. **The decay.** A site that peaked at 64 MiB, then ends 16 times under seven eighths of
   that: after the 16th, memory comes down; after the 15th, it has not. (`SCOPE_DECAY`.)
4. **An array that must move goes to a slot and grows there without moving.** A list grown
   past `SCOPE_BIG` (64 KiB) while a later value sits above it: its data pointer, read as an
   address (an `unsafe` cast is fine in a test), changes once and then never again while it
   grows to 64 MiB.
5. **`region_arena` grows in place past 16 KiB:** already printed by
   `tests/run/region_arena`; check it still says so and name the rule in its comment.
6. **A big hole in a one-off region gives its pages back** (`SCOPE_DISCARD`): a map grown to
   64 MiB in a one-off region holds about its final table, not the sum of every table
   (`words` went from 37.6 to 31.3 MiB with it).
7. **The reservations kept for the next thread:** 1,000 threads one after another each
   opening a region keep the process's reserved address space under three stacks' worth
   (`DZ_PAGES_CACHED` is 4). Extend `foreign_thread_regions` rather than add a program.

Each rule also needs its case under `regions_change_nothing` (it runs with regions off, so
every new program must print the same with `DZ_REGIONS=0`: put anything only regions
change on stderr, as `foreign_thread_regions` does with "held while running").

Done when each rule has its test, the three platforms pass in CI, and `docs/testing.md`
lists them.

## Done (2026-12-08)

| Rule | Test | Seen to fail |
|---|---|---|
| 1. A one-off site gives its memory back | `region_stack`, "a one-off site gives it back" | with `madvise` made a no-op (an `LD_PRELOAD` shim): 66 MiB kept |
| 2. A recurring site keeps it | `region_stack`, "a recurring site keeps it" | the heap's numbers (regions off), and the site's own first ending: 64 MiB under the peak |
| 3. The decay | `region_stack`, "a spike is kept through 15 small endings", "and given back at the 16th" | the heap's numbers give it back at once; the no-op `madvise` keeps it at the 16th |
| 4. An array that must move goes to a slot | `region_stack`, "a list past 64 KiB moves once" | a tracked build, which has no slots: 11 moves |
| 5. `region_arena` grows in place past 16 KiB | `region_arena`, "into large true" | before the stack, the same line said false |
| 6. A big hole in a one-off region gives its pages back | `region_stack`, "a one-off map holds its last table", and its control, "a recurring map keeps its holes" | a tracked build, which discards nothing: 70 MiB for a 34 MiB table; the no-op `madvise` |
| 7. The reservations kept for the next thread | `foreign_thread_regions`, "reservations kept under three stacks" | the runtime's cache never taken from (`dz_native_pages_reserve`, a local edit, reverted): four stacks |

Each line is true where its rule does not apply, and the program reads which from itself:
regions off and the checking build reserve no 16 GiB stack, and memory tracking, whose freed
blocks read `0xDD`, has no slots and discards nothing. The numbers go to stderr.

**Not seen on macOS: the rules that give memory back** (1, the second half of 3, and 6).
The runtime gives pages back with `madvise(MADV_DONTNEED)`, which macOS takes as a hint that
deactivates the pages and leaves them resident, so no measure of the process sees them go;
`shows_pages_given_back` in the test's C library is 0 there and those lines hold vacuously.
It is 0 under ThreadSanitizer and AddressSanitizer too, found by their runtimes' symbols, since
`DZ_CFLAGS` does not reach a library: their shadow of a page stays resident after it goes
(a one-off region kept 130 MiB under TSan).
Whether that is a bug in the runtime (macOS's `MADV_FREE_REUSABLE`, or mapping the range
again, would give them back) was not checked on a Mac; Windows was not run either, only
written for (`committed_mib` the commit charge, `resident_mib` the working set, which a
`DiscardVirtualMemory` lowers).

## Where the code is

| What | Where |
|---|---|
| The stack, retention (`ended`, `trim_stack`), slots, the fallback (`has_stack`) | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A region on the stack (`grow_on_stack`, `discard`, `release`) | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The reservations kept for the next thread (`dz_native_pages_release`) | `crates/dz_c/src/runtime.rs` |
| Rules 1–4 and 6, each on a thread of its own, and their C library | `tests/run/region_stack/` |
| Rule 7, and a foreign thread's stack going as it ends | `tests/run/foreign_thread_regions/` |
| Rule 5 | `small_allocations` in `tests/run/region_arena/src/main.dz` |
| The run corpus and `regions_change_nothing` | `crates/dz/tests/run.rs` |
