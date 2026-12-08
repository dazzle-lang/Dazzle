---
id: T-0478
title: Size the region stack against many threads
milestone: M22
status: done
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

## Measured and done (2026-12-08, Linux)

**Size costs no time.** `mmap` of 1 GiB to 64 GiB with `MAP_NORESERVE` and the first 4 MiB
`MADV_NOHUGEPAGE`: 2.3 µs at every size; `munmap` 3.6 µs untouched, 15 µs with 64 KiB
touched, 162 µs with 4 MiB, the same from 1 to 64 GiB (1 TiB adds 2–3 µs). What costs is the
pages touched, about 155 ns each. T-0476's "13 µs to decommit the whole 64 GiB" is 12.9 µs at
1 GiB too: a fixed cost, against 5.4 µs for only the touched prefix, so giving back only
what was committed stays right.

**How many fit:** 2,046 stacks of 64 GiB, 8,191 of 16, 32,766 of 4, every one stopping at
128 TiB: address space is the limit, not `vm.max_map_count` (1,048,576 here). The runtime's
`MADV_NOHUGEPAGE` splits a reservation in two mappings, so a thread with a stack and slots
takes 4, and 6 with its own stack: on a system with the old limit of 65,530 that is about
10,900 threads, under 4 GiB's 32,766 stacks but over 16 GiB's 8,191.

**What a thread uses**, the stack's highest top in each benchmark (a probe in the generated
C): `json` 152 MiB, `load_once` 128, `parse_then_build` 114, `expr` 112, `words` 37.5,
`frame_systems` 16, the rest under 15; slots held at once at most 3 (`json`), the biggest
128 MiB (`parse_then_build`).

**Threads:** 20,000 one after another, the same at 4, 16 and 64 GiB (the runtime keeps the
reservations, so the run makes 2). 8,000 alive at once: at 64 GiB 5,955 fell back to heap
chunks; at 16 GiB none did. A thread with a stack costs 21–27 µs more than one without when
thousands end together, unmapping what they touched under the kernel's lock, at any size.

**Chosen:** `SCOPE_STACK` 16 GiB (8,191 threads, 107 times the largest stack measured);
`SCOPE_SLOT` 1 GiB as it was; `SCOPE_SLOTS` 8, from 64, so a thread with slots reserves 24
GiB, not 128. Slots stay reserved together on first use: reserving each costs as much as all
of them, and one range keeps `in_slots` one test. A stack that fills now falls back to
chunks from the heap, as a thread with no stack does, where it panicked: `expr` rebuilt with
a 64 MiB stack ran to the same checksum, 4% slower and 41 MiB more; `json` the same. A
region then holds segments and heap chunks together, and `release` tells them apart by
address (`ScopePool::holds`). Left as an idea: slots carved from the top of the stack's own
range, one reservation a thread.

Windows' costs by size are T-0480's to measure.

**Checked once built** (Linux, against the commit before it): the same speed and memory.
User-space instructions counted natively (`perf stat -e instructions:u`, five runs, spread
under 0.01%) within 0.2% on `json`, `expr`, `frame_systems`, `words` and `short_threads`;
peaks and page faults the same (`json` 171.2 against 171.0 MiB, 2,528 against 2,526 faults;
`frame_systems` 21.3 against 21.2 MiB). Callgrind cannot compare the two: under Valgrind
the 64 GiB stack does not reserve, so the build before ran on heap chunks, while 16 GiB
does, so callgrind now measures the stack.

## Where the code is

| What | Where |
|---|---|
| The sizes: `SCOPE_STACK`, `SCOPE_SLOT`, `SCOPE_SLOTS`; `commit_to` (false once the stack is full); `take_slot`; `has_stack`, `holds` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A full stack falling back to heap chunks (`grow`, `grow_on_stack`, `release`) | `crates/dz_project/src/std/memory/scope_arena.dz` |
| `pages_reserve` and the reservations kept for the next thread | `crates/dz_c/src/runtime.rs` |
| A program holding many threads at once, each with a region (write it beside `short_threads`) | `tests/bench_programs/` |
