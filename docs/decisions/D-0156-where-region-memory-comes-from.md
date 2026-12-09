---
id: D-0156
title: Where a region's memory comes from
status: decided
---

**Decided by the user, 2026-12-08:** (1) as proposed, (2) revised to a small region stack
where there is virtual memory, (3) no mode; each is under "What the user decided". The
prototype was merged to `master` the same day (from branch `region-stack`), so (1) is
what `master` does. The study behind it, with every measurement and everything
tried, is T-0476; the Windows run that settles the numbers is
`tests/bench_programs/frame_systems/windows-stack-2026-12-08.md`; what landing it takes is
T-0477 to T-0481.

## The question

A region (§14.6) is released in one step when its scope ends; the spec says nothing of where
its memory comes from, and no program's meaning depends on it. Today (0.4, `master`) a
region bumps through chunks it takes from the C heap and gives them back when it ends. On
Windows, where the heap hands a block above about 1 MiB straight back to the system, a frame
that builds a large temporary pays page faults for it every frame: `frame_systems` takes 1.6
million faults in 600 frames. The user reopened the whole design (2026-12-08): ignore what
D-0046 and D-0047 said of allocators in passing, find what fits Dazzle, Windows first, the
cost of a frame predictable (counted, not timed; no pauses), and speed by default.

## What Dazzle knows that a general allocator does not

Where every region opens and ends, that regions on a thread end in the reverse of the order
they open (they are scopes), and which ones recur. A general allocator (the C heap, Rust's
`HeapAlloc`, mimalloc) has to guess all three. A replay of every program's allocations
(T-0476, "What Dazzle knows, replayed") put a stack per thread ahead of every allocator and
pooling policy tried, close to the replay's ideal.

## The proposal: one region stack per thread

- **The stack.** Each thread reserves one range of address space (16 GiB, T-0478;
  nothing is committed until used) and commits it a MiB at a time. Every region on the
  thread bumps into the top of it; when a region ends, the top comes back down past it.
  A list that is the last thing built grows where it is, at any size. Small values cost a
  pointer bump, as now; what changes is that the memory under them is never handed back and
  fetched again while the program keeps using it.
- **What it keeps.** Each region carries its site, the place in the source it is declared.
  A site's first ending gives back what is committed above the top, so a one-off (a level
  loaded once) is not kept. Past that, the stack keeps committed the most a recurring site
  reached, until that site ends 16 times in a row under seven eighths of it; then the rest
  goes back. A frame whose spike comes back at least every 16 frames keeps its memory; a
  server's worker gives a big request's back after a few ordinary ones. Counted in endings,
  never timed: there is no background thread and no pause.
- **Slots, for arrays that grow under something else.** An array of 64 KiB or more that must
  move to grow, because something was built after it, moves to a slot of its own (a range
  of 1 GiB of address space; 8 a thread) and grows there by committing, never moving again.
  A slot given back keeps its pages for the next such array.
- **Holes.** A block of 16 KiB or more takes a hole a moved array left in its region, by
  size class, before bumping.
- **Unchanged:** `Allocators::Global` is still the C heap (§14.2), and so is everything not
  in a region. The checking build (the sanitizers' builds) keeps regions on the C heap, a
  block per allocation, so the tools still see every block; memory tracking
  (`--track-memory`) keeps them on the stack without slots, holes or discards. Threads Dazzle did not start give their stack
  back as they end, like any thread (`tests/run/foreign_thread_regions`, Linux and Windows).

## Measured

Windows, i7-7700, `cl`, against the heap (regions off), `v040` (0.4, what `master` does) and
`t0471` (the last candidate, regions keeping their large blocks):

| | heap | v040 | t0471 | stack |
|---|---|---|---|---|
| `frame_systems` frame p50 / p99, ms | 12.3 / 70.2 | 12.1 / 71.7 | 11.4 / 68.2 | **9.8 / 61.5** |
| `frame_systems` page faults | 1.63 M | 1.57 M | 1.11 M | **12.7 k** |
| `frame_systems` peak, MiB | 19.8 | 19.4 | 18.8 | 23.6 |
| `frame_temps` run time | 1.00 | 0.99 | 0.33 | **0.33** |
| `expr` run time / peak MiB | 1.00 / 110 | 0.72 / 109 | 0.72 / 111 | **0.68 / 88.5** |
| `json` run time / peak MiB | 1.00 / 169 | **0.78** / 173 | 0.79 / 173 | 0.83 / 170 |
| `astar` run time / peak MiB | 1.00 / 10.4 | 1.01 / 10.1 | 1.00 / 10.2 | **0.90** / 12.5 |
| `words` peak, MiB | 32.7 | 32.7 | 32.7 | 39.5 |
| parse then build, peak MiB | 212 | 325 | 325 | 214 |
| server, held after its big requests, MiB | 8.2 | 19.3 | 20.1 | 14.1 |

Rust's half of the server: 11.9 s, 6.4 MiB held after; the stack's 7.6 s. That Windows run
was the stack before three changes measured since on Linux (below), which cut its memory.

The same machine that evening, with every change since (T-0480, `master` at bfca0e4e;
`tests/bench_programs/frame_systems/windows-stack-2026-12-08-evening.md`), against 0.4: the
machine ran 2–5% slower than in the morning, so each is set against the evening's 0.4.
`frame_systems` 0.86 of 0.4's time, 11.6 thousand page faults against 821 thousand, frames
9.36 / 57.3 ms at p50 / p99 against 11.07 / 62.8, 23.5 against 19.3 MiB; `frame_temps` 0.33;
`astar` 0.89; `expr` 0.98 at 88.4 against 110.5 MiB; `words` 1.05, its peak back to the
heap's 32.7 MiB (39.5 in the morning); `parse_then_build` 211 against 326 MiB; the server
holds 7.8 MiB after its big requests against 0.4's 19.1 and Rust's 6.3, 8% slower than 0.4.
Slower: **`json` 1.10 of 0.4's time** (0.84 of the heap's; 0.4 0.76), which a profile puts
in parsing, 13 ms more kernel time a run with fewer page faults, not yet named (T-0480);
`short_threads` 1.16; `nbody` 1.07, which makes almost no allocations.

Linux, clang, median of 5 to 7, the stack as it is now (`region-stack` at e3861a6b and
the smaller margin above the top), against 0.4:

| | heap | v040 | stack |
|---|---|---|---|
| `frame_systems` run time / peak MiB | 1.00 / 17.6 | 0.98 / 17.7 | **0.91** / 21.2 |
| `expr` | 1.00 / 86.6 | 0.84 / 86.9 | **0.78** / 87.4 |
| `json` | 1.00 / 164 | 0.77 / 171 | **0.71** / 171 |
| `words` | 1.00 / 30.5 | 1.00 / 30.4 | **0.96 / 31.4** |
| `astar` | 1.00 / 7.9 | 0.99 / 8.0 | 0.97 / 9.7 |
| `generics` | 1.00 / 20.6 | 1.01 / 21.2 | 1.00 / **17.2** |
| `nbody`, `ecs` peak MiB | 2.3, 1.8 | 2.3, 1.9 | 2.3, 1.7 |
| parse then build | 1.00 / 209 | 0.76 / 324 | **0.71 / 212** |
| server: time / held after its big requests, MiB | 2.93 s / 17–21 | 2.39 s / 30.8 | **2.43 s / 6.1** |

Rust's half of the server on Linux: 3.46 s, 13.0 MiB held after. The three changes:

- **Small pages for a reservation's first 4 MiB.** Where transparent huge pages are on for
  every mapping (Linux, often), a stack's first touch took 2 MiB: `nbody` was 6.1 MiB
  against the heap's 2.3. Past 4 MiB, huge pages, worth much to a region holding much
  (`json` 0.131 s with them, 0.193 without). Linux only; Windows has no such pages.
- **A one-off region's big holes give their pages back.** A table that doubles leaves the
  old ones as holes no larger table fits in; a freed block of 256 KiB or more, in a region
  whose site has not ended before, gives its pages to the system and stays a hole
  (`words` 37.6 → 31.3 MiB). A recurring region keeps them: its next opening reuses them.
- **64 KiB kept above the top after a trim, not a MiB**, on every thread: the server's
  held memory 12.3 → 6.1 MiB, the same speed.

**What it costs:** more peak where a region recurs and the stack keeps what its spike
used, which is what saves the faults (`frame_systems` 21.2 against 17.6 MiB; `astar` 9.7
against 7.9); a few percent where one opening frees many small blocks, which only a
`realloc` reuses so a new allocation stays one pointer bump (`json` 171 against 164).
`json` was 7% slower than 0.4 on Windows (0.314 s against 0.294), not reproduced on Linux.
And address space: a thread's stack is 16 GiB of it (T-0478), and the runtime keeps up to four
released ones, with 64 KiB of memory each, so that a thread started after another does not
reserve and release its own (20,000 short threads: 0.90 s, 0.4 0.86, 1.6 before).

**Faults are the frame programs' cost.** A build giving everything back at every region's
end brings `frame_systems`' faults back (5 thousand to 307 thousand) and its time back to
the heap's, 3.91 s to 4.28 (heap 4.25): on Linux about 1.2 µs a fault, which is what the
stack saves; on Windows the same arithmetic gives about 1 µs a fault, from `frame_temps` and
`frame_systems` alike.

## Tried and set aside

The C heap's chunks (0.4); keeping a region's large blocks when their size recurs (T-0471,
`reuse-region-blocks`) and keeping freed ones too (`keepfreed`); a pool holding freed blocks
under the regions' recent peak (`window-pool`); mimalloc in front of everything
(`alloc-compare`): each faster than 0.4 somewhere, none near the stack on Windows' faults and
frame times. Slots for every big block, not only for arrays that had to move: `frame_systems`
reached 45 MiB.

## What the user decided

1. **Regions on one stack per thread, as above, on 64-bit targets with an operating
   system.** Decided as proposed. It replaces T-0471, which never reached `master`.
2. **Targets without 64 bits of address space or without virtual memory.** Decided, revised
   from what was first proposed (heap chunks for both). A 32-bit target with virtual
   memory (a handheld running Linux, as the RG35XX does) keeps the region stack, smaller: a
   reservation of a few hundred MiB a thread and fewer, smaller slots, sized by T-0479
   (256 MiB and 4 of 64 MiB), since about 3 GiB of address space is all such a process
   has. **The web is not such a target** (corrected by the user, 2026-12-09, T-0479): this
   point first named it beside the handheld, but WebAssembly has no virtual memory. Its
   memory is one range that only grows, with no holes and nothing given back, and
   Emscripten's `mmap` is `malloc` and a zeroing, so a reservation would take and zero all
   of it at once. The web takes heap chunks from the start, as a board does. A stack that fills already falls back to heap chunks (T-0478), so a small
   one is safe, and the frames that recur keep their memory there too. Only a target with
   no virtual memory (boards, M17; the web) takes regions' chunks from the heap from the start, as
   0.4 did, which is still faster than no regions (`json` 0.78 of the heap's time on
   Windows). Not a fixed buffer, which a program would have to size.
3. **A memory-over-speed mode.** Measured (Linux): a build that gives everything back at
   every region's end runs the server 45% slower (2.43 s to 3.51; Rust 3.46) for a peak of
   25.5 MiB instead of 31–37 (Rust's 25.5) and 10.1 MiB held after a burst, where the
   default now holds 6.1, less than Rust's 13.0. Gentler settings were worse on both
   counts. So such a mode buys a server only its peak, at nearly half its speed.
   Decided: **no mode.** The default already holds less than Rust once a burst has
   passed. What could still lower a server's memory is on the heap's side: on Windows, the
   Segment Heap (Windows 10 2004 and later, a line in the program's manifest). Read
   about, not measured: it gives a block of 508 KiB or more straight back to the system
   when freed, with no cache, the cost the stack was built to avoid, and Chrome turned it
   off for 10% more CPU (2020); it saves memory (Edge, up to 27%). Worth measuring only
   for a program whose memory is mostly on the heap, and only as the program's choice.

## What landing it takes

Not decisions; the work once (1) is decided, on `master`, each a task:

- A thread that cannot reserve its stack falls back to chunks from the heap instead of
  panicking: prototyped (`ScopePool::has_stack`), pinned by `regions_run_without_their_stack`
  on Linux, a capped address space, which is also how Valgrind runs a program (it panicked
  before). Sized by T-0478: 16 GiB a stack and 8 slots, 8,191 threads at once in 128 TiB;
  a stack that fills falls back to heap chunks too, where it panicked.
- (2)'s fallback, chosen per target by `#if`. It is the one above, taken from the start.
  Built (T-0479): the sizes by `POINTER_64` / `POINTER_32`, and `SCOPE_RESERVES`, false on
  the web, which makes `has_stack` and `take_slot` answer no without reserving.
- Tests that pin each rule: a one-off site gives its memory back, a recurring one keeps it,
  the decay after 16 short endings, an array moved to a slot grows without moving,
  `region_arena`'s growing in place past 16 KiB; the matched cases the run corpus needs.
- The experiment's markers out of `scope_pool.dz` and `scope_arena.dz`; their `Where the
  code is`; `docs/log/`; the website's pages that describe what a region costs.
