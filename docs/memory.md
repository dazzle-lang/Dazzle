# Where a program's memory comes from

The runtime's memory as it is on `master`: where a compiled program's allocations go, what
the region stack keeps and gives back, and which test holds each rule. It is for whoever
changes `std/memory` or the runtime's pages natives. The language's side is spec §14
(§14.2 the standard allocators, §14.6 placement), which says what is placed where and
nothing of where a region's memory comes from: no program's meaning depends on it.

The design is D-0156, decided 2026-12-08: one region stack per thread on 64-bit targets,
what `master` does; a smaller one on 32-bit targets with virtual memory and heap chunks
without it (section 8); no memory-over-speed mode (section 9). The study behind it, with
every measurement and everything tried, is T-0476. Every number below is quoted from D-0156,
T-0476 or T-0478, which name the machine and the run; none is measured here.

The code: `crates/dz_project/src/std/memory/scope_pool.dz` (the stack, what it keeps,
slots, the fallback), `scope_arena.dz` beside it (a region), `shared_arena.dz` (a shared
region, section 11), `turn_arena.dz` (two used in turn, section 13), `checking.dz` (the natives'
declarations), and `dz_native_pages_*` in `crates/dz_c/src/runtime.rs`.

## 1. The parts

| Memory | What goes in it | Where it comes from |
|---|---|---|
| the heap, `std`'s `Allocators::Global` | whatever placement cannot put elsewhere (§14.6's last row); every value with regions off | `malloc` and `free` (§14.2) |
| a region, `ScopeArena` | values that never leave the scope that builds them (§14.6) | the thread's region stack (sections 2 to 6); chunks from the heap where there is none (section 7) |
| an owner arena, `OwnerArena` | a container's contents, emptied only all at once (T-0120) | its owner's allocator |
| one of two regions used in turn, `TurnArena` | a local's value, where the local is replaced whole on every pass of a loop (T-0398) | chunks from the heap, and slots (section 13) |
| a shared region, `SharedArena` | what another thread may grow and would otherwise be in a region: lent to a `parallel` call, a `parallel for`, or a function that `lends` it (§22.6, D-0161) | chunks and blocks from the heap (section 11) |

Only regions use the stack. A region is declared first in its scope by the generated C
(`open_region` in `crates/dz_c/src/lower.rs`), and carries its **site**: a 32-bit FNV-1a
hash of `module:path:line:column` of its block, the path the file's inside its module's
folder with `/` between, and the lowest bit set, in `m_site`. So a program's sites are the
same wherever it is checked out and on every system; with the absolute path, which of them
shared a slot of the table below depended on the folder (T-0490). The site is how the stack
tells a region that recurs from one opened once; nothing else reads it.

Three switches change this:

- **Regions off** (`[build] regions = false`, or `DZ_REGIONS=0` in the environment): no
  region, every value on the heap.
- **Memory tracking** (`--track-memory`, the flag `TRACK_MEMORY`): regions stay on the
  stack, but there are no slots, no holes kept and no discards (sections 4 and 5), and every
  block a region frees, and all it held when it ends, is overwritten with `0xDD` (T-0131),
  so a value that outlived its region reads something recognisably wrong.
- **The checking build** (`memory_checking()`): regions take one heap block per allocation,
  so AddressSanitizer sees every one (section 7).

## 2. The region stack

Each thread has one pool, `SCOPE_POOL`, a `#[thread_local]` `ScopePool`. The first time a
region on the thread needs memory, `has_stack` reserves `SCOPE_STACK`, 16 GiB of address
space, with nothing committed; a region that never allocates reserves nothing and costs four
stores to set up and one test to end (T-0315). `commit_to` commits the stack from its base
as the top passes what is committed: what is committed doubles from `SCOPE_MARGIN`, 64 KiB,
until it reaches `SCOPE_COMMIT`, 1 MiB, and grows in whole multiples of that from then on.
So a thread whose regions stay small commits only the margin a trim keeps, and ending them
gives nothing back: committing 1 MiB at once, a thread per small job committed 1 MiB and
gave back 960 KiB, two system calls each, which made `short_threads` 12% slower than 0.4 on
Windows (T-0517).

Why 16 GiB: reserving costs the same at every size (2.3 µs on Linux from 1 to 64 GiB,
T-0478), so the size is set by how many threads hold a stack at once in a 64-bit process's
128 TiB: 8,191 at 16 GiB, 2,046 at 64. The highest any benchmark's stack reached is `json`'s
152 MiB, 107 times under it (T-0478).

**Segments.** A region's memory on the stack is one or more segments, each a chunk that
starts with `SCOPE_HEADER`, 48 bytes, six words, so the memory after it is aligned to 16:

| Word | Holds |
|---|---|
| 0 | the region's chunk before this one |
| 1 | the chunk's capacity in bytes, header included |
| 2 | the region's first slot (in the checking build, its first large block) |
| 3 | the region's table of holes (section 5) |
| 4 | the segment below this one on the stack |
| 5 | 1 once the segment's region has ended |

Words 2 and 3 are read from the region's current chunk only and move to each new one. A
chunk from the heap (section 7) has the same header and leaves words 4 and 5 unused.

**Bumping.** `alloc` is a pointer bump in the region's current chunk, for anything under
`SCOPE_LARGE` (16 KiB) that fits; everything else is `alloc_slow`. When the chunk is full,
`grow_on_stack` grows it where it is if it is the top segment (`extend`), to what is needed
rounded up to `SCOPE_STEP` (16 KiB); otherwise `push_segment` starts a new segment on top,
sized the same way, and the region continues there. So the last thing built grows in place
at any size, copying nothing (`resize_in_place`).

**The top comes down.** A region that ends marks each of its segments dead (word 5,
`drop_segment`), and the top comes down past every dead segment on it, following word 4.
Regions on a thread end in the reverse of the order they open, since they are scopes, so a
region's segments are nearly always on top when it ends. A segment that is not, because a
`ScopeArena` used by hand (as `tests/run/region_arena` does) ended out of order, stays in
place, dead, until what is above it ends. Nothing under the top is reused, nothing moves, and
the stack never compacts.

**An outer region grows on the heap.** A region whose chunk is under another's, because a
region opened after it is open and has memory, grows by a heap chunk (section 7), not by a
segment on top: a segment there would hold the inner region's memory under it once that
ended, until the outer one ended too. A game's world, in `on start`'s region and growing in
each system's, did that every time its chunk filled: `game_frames` climbed to 78 MiB over
100,000 frames, the heap's 4.9 (T-0494). A region whose first allocation comes while another
is open cannot tell that one from a region of its own callee's, and takes a segment on top;
its later growth is on the heap, so it strands at most once.

**A region's release** (`ScopeArena::release`) runs in this order, and a change must keep
it: its slots, listed from its current chunk, which is read before the chunks go; its
chunks, newest first, each a segment marked dead or a heap chunk given to the pool
(`ScopePool::holds` tells them apart by address); then `ScopePool::ended` with the region's
site, once the top is already down, which decides what the stack keeps.

## 3. What the stack keeps

Memory committed above the top is what the next region uses without a page fault. Keeping
it is the stack's gain on a program that recurs, a frame, and its cost in peak memory
(section 9). `ended` decides it, counted in region endings, never timed: there is no clock,
no background thread and no pause (D-0156: a frame's cost counted, not timed).

- **A one-off gives its memory back.** A site's first ending on the thread (`recurs` is
  false) trims: `trim_stack` gives back what is committed above the top, all but the
  margin, and `trim_slots` gives back every free slot's pages. Before this, `load_once` kept
  its 128 MiB of scratch while it built its world on the heap, 250 MiB in all (T-0476, "The
  region stack, built"). The sites a thread has ended are a table of `SCOPE_SITES` (512)
  words: a site goes in the first free one of the `SCOPE_SITE_PROBES` (8) from `site % 512`,
  and only a site that finds all eight taken pushes out the one in its own, which then ends
  as a first ending again. With one slot a site, two regions that recur every frame and
  share a slot pushed each other out, and gave their memory back every frame:
  `frame_systems`, built where its keys did, took 612,155 page faults to 6,898 and 4.39 s
  to 3.62 (T-0490).
- **A recurring site keeps its peak.** `m_high` is the most the top reached since the
  peak's site last ended. A recurring site that ends with `m_high` above `m_stack_peak`
  makes that the peak and itself its site (`m_peak_site`).
- **The decay.** An ending of the peak's site under seven eighths of the peak (`SCOPE_DECAY_EIGHTHS`) is a miss;
  one at or above it clears the count. At `SCOPE_DECAY` (16) misses in a row, the peak
  comes down to what the site reached this time and the stack is trimmed to it, free slots
  too. Other sites' endings change neither the peak nor the count. A frame whose spike
  comes back at least every 16 frames keeps its memory; a server's worker gives a big
  request's back after 16 ordinary ones. The server held 60 MiB to its end without the
  decay, 16 with it (T-0476, "Retention, slots and a server, built").
- **The margin.** A trim keeps committed the top, or the peak, rounded up to `SCOPE_MARGIN`
  (64 KiB), plus `SCOPE_MARGIN` more, so a region opened next costs no commit. 64 KiB, not
  the MiB it was, on every thread: the server's memory held after a burst went from 12.3
  to 6.1 MiB at the same speed (D-0156; T-0476, "Tightening the stack's memory").

## 4. Slots

An array that must move to grow, because something was built after it in its region, left
each array it outgrew as a hole until the region ended: `words` took 26% more than the heap,
parse then build 17% (T-0476, "The region stack, built"). So in `realloc`, a block that
cannot grow where it is and whose new size is `SCOPE_BIG` (64 KiB) or more, at an alignment
up to 64, moves to a **slot**: `SCOPE_SLOT`, 256 MiB of address space of its own, where it
grows by committing (`grow_slot`) and never moves again. Parse then build went from 244 to
212 MiB with slots, `json` from 187 to 171 (T-0476).

In a region whose site has not ended before (`on start`'s, or one opened once), a big array
moves to a slot as soon as it grows past `SCOPE_BIG`, even where it could grow in place
(T-0522): grown in place at the top of a chunk and freed in its middle, it left a hole the
next array, bumped at the new top, never took. An ECS whose world was in `on start`'s region,
its systems replacing a 2 MB list each frame, took heap chunks doubling to 165 MiB, a commit
of 604 MiB in 200 frames; with this, 93 MiB, and 22 thousand page faults against 136
thousand. A region that recurs takes its whole chunk back at its end, so there an array
still grows in place, unless the region holds a hole of `SCOPE_BIG` or more
(`holds_big_hole`): then its opening frees big arrays as it goes, and what the array bumps at
the top stays until that opening ends, which may be a level of frames away. An event queue
in a level's region, taken and refilled every frame (`take` leaves it empty in its own home,
§6.4), held every frame's queue, 412 MiB by a level's 100th frame; with this, 11.8 MiB, the
heap's 10.8, in half the time (`double_buffer`, T-0566).

- The array starts after `SCOPE_SLOT_HEADER` (64 bytes: the region's slots before and after
  this one, a list that starts at word 2 of the region's current chunk), 64 so what follows
  is aligned for anything a region holds, and then `SCOPE_SLOT_STAGGER` (576 bytes, nine
  cache lines) further for each slot before it (`ScopePool::slot_start`). Every slot starts
  on a boundary of its size, so with one offset the arrays of a query's storages, walked at the
  same row, sat at one offset modulo 4 KiB, in the same cache sets, and a load waited on a
  store to another array as though they overlapped: `ecs_frames` with its world in a region
  ran 0.645 s against the heap's 0.224, for the same instructions in 3x the cycles; staggered,
  0.246 (T-0526).
- A thread has `SCOPE_SLOTS` (64), reserved together, 16 GiB, the first time one is needed:
  reserving one costs as much as all of them, and one range keeps `in_slots` one test. The
  most any benchmark held at once is 3 (`json`), the biggest 128 MiB (`parse_then_build`)
  (T-0478); but an ECS world in a region holds about thirty for its whole run, a storage's
  values, entities and index each past 64 KiB, and with 8 slots of 1 GiB every list its
  systems built after them found none (T-0522). 64 is what `m_slot_held`, a `u64`, holds.
- A slot commits what its array needs, or a quarter more than it has, rounded up to
  `SCOPE_SLOT_STEP` (64 KiB), up to its end: a list that doubles commits as it does. It
  doubled its commit before, which held 128 MiB for a 64 MiB list in a one-off region once
  such a list went to a slot (T-0522). An array past 256 MiB, or one that finds every slot
  held, moves as it would without slots, into its region's chunks.
- A slot given back, by its array being freed or its region ending, keeps its committed
  pages for the next array: `take_slot` picks the free slot with the fewest pages that are
  enough, or else the most. The stack's trims (section 3) give free slots' pages back.
- Only arrays that had to move: slots for every big block made `frame_systems` 45 MiB
  (D-0156, "Tried and set aside").

## 5. Holes

A block freed in a region stays the region's until it ends, with two exceptions, neither on
`alloc`'s path:

- **The last allocation** in the current chunk, freed, moves the bump back: a value built
  and dropped at once, the key `HashMap::insert` already had, costs nothing.
- **A block** freed elsewhere becomes a hole in a table of
  `SCOPE_CLASSES` (48) lists by size class, class `k` holding blocks of at least `2^k`
  bytes (T-0398). The table is allocated in the region when first needed and hangs from
  word 3 of its current chunk. A hole's first word links to the next of its class, and its
  second is its size, doubled, plus one if its pages were discarded. A `realloc` of any
  size, an `alloc` of `SCOPE_LARGE` (16 KiB) or more, and a smaller `alloc` that finds
  its chunk full take a hole before bumping or growing (`take_spare`): the head of the
  class above the size, whose every block fits, or else the head of the size's own class if
  it is big enough, since a 72-byte block freed is in the class of 64 (T-0495). A block of
  `SCOPE_LARGE` or more looks further (`take_big_spare`): the first big enough among
  `SCOPE_SPARE_WALK` (8) of its own class, and the head of up to `SCOPE_SPARE_UP` (2)
  classes further up (T-0522: a 480 KB list built each frame never took the 1.9 MB hole two
  classes up, nor a same-class hole under a smaller one at the head; T-0547: small blocks
  walking too cost `json`, many small strings, 2% more instructions). `alloc` never looks, so it stays one test and a bump; a small block reaches the holes only once
  its chunk is full. That is what bounds a region that lives as long as the program and
  frees as it goes: `on start`'s holding a world of boxes, one dying and one born each frame,
  kept every box to its end, 253 MiB after 4 million frames, and holds 1.9 now, the
  heap's 1.8. The cost: `json` frees 680 thousand small blocks inside one opening, which
  later blocks reuse only where its chunk fills, 169 MiB against the heap's 164 (D-0156;
  T-0476, T-0495).

**Nothing is lost when a hole is used again** (T-1546). A block is freed by the size it was asked for, so
what a hole had over was lost to the region for good: each time one was used again it came back smaller, and
a list of texts of many lengths, its oldest taken out as each new one came, kept its region growing, 438 MiB after a million
texts of which it held 41. Four things hold that now:

- Every block is a multiple of 8 bytes, and no less than 16 (`rounded`), so each can be a hole, starts where the next may,
  and is sized the same as it is made and as it is freed. The checking build keeps the size asked for.
- What a hole has over is a hole of its own (`split_spare`). One with 8 bytes over is passed by, since they would be neither.
- Before the region grows, if its holes are half of its chunk or more, `fit_spare` looks for one in every class. If a
  quarter of the chunk was freed since that was last done, holes side by side are first made one (`tidy`: a merge
  sort of the lists by address, in place), and those at the end of what the chunk has given out are given back to its
  bump. One that frees little is never searched: `json` is not. What dividing a block leaves does not count as freed, or
  one big hole would have the region put in order at every allocation from it.
- A block that grows as the last in its chunk has the chunk made longer (`resize_in_place`), unless half of it is holes:
  then it moves, below `SCOPE_BIG`, and is placed as any other. A list filled and then kept, as the oldest of its kind goes, was always
  the last, and grew its region 134 MiB in three million turns.

**The discard.** A freed block of `SCOPE_DISCARD` (256 KiB) or more, in a region whose site
has not ended before on this thread (`ScopePool::seen`), gives its whole pages to the system
(`pages_discard`) and stays a hole; its first 4 KiB stay, since they hold the hole list's
link. A table that doubles takes its new table before it frees the old, so no later table
fits the holes the earlier ones left, and a region opened once would hold all of them to
its end: `words` went from 37.6 to 31.3 MiB, the heap's (D-0156). A region that recurs keeps
its holes, since its next opening bumps through the same pages; discarding from 64 KiB
instead changed nothing (T-0476). A recurring site's first opening discards too: it is not
known to recur until it has ended once.

## 6. Threads

The pool is built on a thread's first read of `SCOPE_POOL` and dropped as the thread ends
(spec §7.7): on Windows by a fiber-local slot's callback, on Linux by a `pthread` key's
destructor, on macOS by `_tlv_atexit`; the main thread's at exit. The drop is registered
on that first read, on any thread, so a thread a C library started gives its stack back as
Dazzle's own do. Each `parallel` worker is a thread with its own pool (§22.6).

The pool's `Drop` frees the heap chunks it kept (section 7), gives back the stack's pages
above `SCOPE_MARGIN` and releases the reservation, gives back the free slots' pages and
releases theirs, and frees the site table.

**The runtime's kept reservations.** `dz_native_pages_release` keeps up to
`DZ_PAGES_CACHED` (4) released reservations, and `dz_native_pages_reserve` takes one of the
exact size asked before it reserves another, under one process-wide lock. A kept stack has
its first `SCOPE_MARGIN` still committed, so the next thread's first region faults nothing.
Before this, a thread paid about 35 µs to give back, release and reserve its stack, more
than the thread itself: 20,000 short threads ran 1.6 s against 0.4's 0.86, and now 0.90
(D-0156; T-0476, "Threads that come and go"). Only the committed pages are given back,
not the whole range: on Linux that is 5.4 µs against a fixed 12.9 (T-0478). What it holds:
four ranges of address space and 64 KiB of memory each, at most.

## 7. Heap chunks

A region's memory is chunks from the C heap, as 0.4's regions were, in four cases:

- **The region is under another**: it grows while a region opened after it is open and has
  memory (section 2, T-0494).
- **The reservation fails** (`has_stack` is false, and stays so: `m_no_stack`): too little
  address space, from a 32-bit process, `ulimit -v`, Valgrind, which caps it, or more
  threads alive at once than 128 TiB holds stacks. Each panicked before (T-0476, "Where a
  stack cannot be reserved").
- **The stack fills**: `commit_to` past `SCOPE_STACK` returns false, and the region's next
  chunk comes from the heap (T-0478; it panicked before). A region can then hold segments
  and heap chunks together, which `release` tells apart by address (`ScopePool::holds`).
- **The checking build**, below.

A heap chunk is at least `SCOPE_CHUNK` (64 KiB) and at least twice the region's last, so a
growing container settles in a few (T-0099). `ScopePool::take` gives the first chunk on the
pool's list big enough, or a new one from `malloc`. When the region ends, `give` keeps a
chunk on the list if one within a quarter of its size went back to the heap before (the
last `SCOPE_NOTED`, 16, sizes are remembered), and frees it otherwise: a region's ordinary
chunks recur and stay, the big ones a one-off grew into go back. Within a quarter, since
chunks double and each would otherwise pass for a recurrence of the one before.

What the fallback costs where regions recur, the same binaries with their address space
capped at 4 GiB and not (Linux): up to 17% slower and up to 2.7 times the memory, `expr`
0.093 s to 0.106 and `frame_temps` 5.6 MiB to 15.0 (T-0476). It is a fallback, not a mode.

**The checking build** is `DZ_CHECK_MEMORY`, on by itself when the C is built under
AddressSanitizer and off there with `-DDZ_CHECK_MEMORY=0` (T-0370); `std` reads it as
`memory_checking()`, a constant. It has no stack and calls no `ended`. Every allocation at
an alignment up to `SCOPE_LARGE_ALIGN` (16) is a block of its own from `malloc`, behind
`SCOPE_LARGE_HEADER` (32 bytes: the blocks before and after it and its size), given back
when it is freed or the region ends; a chunk holds one allocation and is freed, not kept.
So a read of a region's memory after its end is a use after free the sanitizer reports.

## 8. Per system

| Native | Windows | Linux and macOS |
|---|---|---|
| `pages_reserve` | a placeholder, `VirtualAlloc2(MEM_RESERVE \| MEM_RESERVE_PLACEHOLDER)`; without them `VirtualAlloc(MEM_RESERVE)`; both `PAGE_NOACCESS` | `mmap` read-write, `MAP_PRIVATE \| MAP_ANONYMOUS \| MAP_NORESERVE` |
| `pages_commit` | the range split out of its placeholder (`VirtualFree(MEM_RELEASE \| MEM_PRESERVE_PLACEHOLDER)`) and replaced by a piece reserved and committed at once (`VirtualAlloc2(MEM_REPLACE_PLACEHOLDER \| MEM_COMMIT)`); a piece's decommitted pages, or a plain reservation's, `VirtualAlloc(MEM_COMMIT, PAGE_READWRITE)` | nothing; on macOS `madvise(MADV_FREE_REUSE)` |
| `pages_decommit` | a piece inside the range back to a placeholder (`VirtualFree(MEM_RELEASE \| MEM_PRESERVE_PLACEHOLDER)`), those joined (`MEM_COALESCE_PLACEHOLDERS`); a piece that sticks out, or a plain reservation, `VirtualFree(MEM_DECOMMIT)` | `madvise(MADV_DONTNEED)`; on macOS `MADV_FREE_REUSABLE` |
| `pages_discard` | `DiscardVirtualMemory`, a piece at a time where the range crosses pieces: the pages stay committed | as `pages_decommit`, over the whole system pages inside the range |
| `pages_reuse` | nothing | nothing; on macOS `madvise(MADV_FREE_REUSE)` |
| `pages_small` | nothing | `madvise(MADV_NOHUGEPAGE)`, where defined |
| `pages_release` | kept (section 6), or each piece and placeholder `VirtualFree(MEM_RELEASE)` | kept, or `munmap` |
| the kept reservations' lock | an `SRWLOCK` | a `pthread` mutex |

**Windows.** Committed memory counts against the commit limit as it is committed, so a
commit can fail; `commit_to` then panics ("out of memory committing"), where a full stack
falls back. A `cl` executable reads a `_Thread_local` with three dependent loads and a
fourth for `_tls_index`, where Linux takes one (T-0480, from reading), so `free`, `realloc`
and `resize_in_place` test the region's own chunk (`in_chunk`) before they ask the pool
whether a block is in a slot. A page fault costs about 1 µs (D-0156, from `frame_temps` and
`frame_systems`).

**Placeholders** (T-0509). On Windows 10 a page committed into a range reserved earlier
costs about 1.9 µs at its first touch, one in a range reserved and committed in one call
about 0.85, and `malloc`'s 0.6 to 0.8 (the i7-7700, 19045): `json`'s parse faulted 26,000 of
the first kind and ran 23 ms slower than 0.4's, which faulted 32,000 of `malloc`'s. So a
reservation is a placeholder (Windows 10 1803 and later), and a commit replaces the range it
asks for with a piece, an allocation reserved and committed in one call. A decommit gives
the pieces inside its range back as placeholders, joined into one, so that the stack grows
into pieces again: a piece's pages decommitted and committed again where they are fault at
the slow cost. Most of what is cheaper is that Windows maps pages written in order in a
piece, past its first 64 KiB, a whole aligned 64 KiB at a fault, so a piece being filled
holds up to 15 committed pages beyond the last one written: `ecs_frames`' eight growing
slots hold 79 pages, 316 KiB, more than with plain reservations. No call to the system takes more than one piece, so each native walks its
range a piece at a time, and reads each with `QueryVirtualMemoryInformation`, 0.85 µs, where
`VirtualQuery` walks the page tables of what it reports: 5 µs on a 1 MiB piece, 1.3 ms on
128 MiB committed. A commit makes three calls where it made one, and a trim one a piece.
Without placeholders (Windows before 1803), or where reserving one fails, a reservation is a
plain one, which the walks take as a placeholder that will not split. Not measured on
Windows 11, where the i5-13500 never showed `json`'s gap.

**Linux.** Committing is nothing: `MAP_NORESERVE` maps the range at once, and a page costs
memory when it is first touched. Where transparent huge pages are on for every mapping, a
stack's first touch took 2 MiB (`nbody` 6.1 MiB against the heap's 2.3), so the stack's
first `SCOPE_SMALL_PAGES` (4 MiB) have small pages, set by the pool as it reserves it
(`pages_small`); past them huge pages are worth much to a region holding much (`json` 0.131 s
with them, 0.193 without) (D-0156). A slot is the same: the slots are one reservation, but
each slot's first 4 MiB are made small pages before it is first committed, since an array in
a slot took a whole 2 MiB page however small it was, and a world of thirty arrays held 39 MiB in an ordinary region against 11 in a
shared one, 5% slower a frame for zeroing them (T-0551). An array past 4 MiB still gains huge
pages; `json` pays about 3,000 page faults more, some 5 ms, once. That splits each reservation
into two mappings, and a slot used into two more, which count against `vm.max_map_count`
(T-0478). A page fault costs about 1.2 µs
(D-0156).

**macOS** runs the POSIX branch, where `madvise(MADV_DONTNEED)` only deactivates pages: they
stay resident and counted until the system wants them. So pages go back with
`MADV_FREE_REUSABLE`, which takes them out of the process's footprint (`phys_footprint`)
at once, and `MADV_FREE_REUSE` puts them back before they are used again: in
`pages_commit`, where a region takes a discarded hole again (`take_spare`, told by the
hole's second word), and over what the stack keeps above its top when a one-off region
that discarded ends. A write without it costs only the accounting, so a heap chunk's holes
are left without it (T-0482, which cites XNU's sources). The kernel rounds these ranges out
to whole pages, 16 KiB on Apple silicon, so `pages_discard` rounds in to whole system pages
itself on every POSIX system. Written without a Mac: CI's macOS row is what runs it.

**Targets without a stack**, without 64 bits of address space or without virtual memory:
D-0156's point 2, built by T-0479. A 32-bit target with virtual memory (a handheld running
Linux) keeps the region stack, smaller, since its process has about 3 GiB of address space:
under `#if POINTER_32`, `SCOPE_STACK` is 256 MiB a thread and the slots 4 of 64 MiB, a stack
that fills falling back to heap chunks as it does here. A target with no virtual memory
takes the heap chunks of section 7 from the start: `SCOPE_RESERVES` is false, and
`has_stack` and `take_slot` answer no without calling `pages_reserve`. **The web is one**:
WebAssembly's memory only grows, with no holes, and Emscripten's `mmap` is `malloc` and a
zeroing, so a reservation would take and zero all of it at once (the user's call,
2026-12-09). Nor can it give pages back, so `pages_discard` and `pages_decommit` do nothing there: a
large hole's pages stay the program's, and the hole is used again as anywhere. Emscripten answers
`madvise` with "unsupported syscall" on the console, four times for a list of 200,000 strings (T-1096). Nothing runs the 32-bit sizes yet: the run corpus on the web (T-0502) is the
first 32-bit build, and the web does not use them; a 32-bit Linux build would.

## 9. What it costs

The stack trades peak memory where a region recurs for the faults that memory saves. From
D-0156, Linux, clang, against the heap with regions off:

| | heap | 0.4 | stack |
|---|---|---|---|
| `frame_systems` time / peak MiB | 1.00 / 17.6 | 0.98 / 17.7 | 0.91 / 21.2 |
| `astar` time / peak MiB | 1.00 / 7.9 | 0.99 / 8.0 | 0.97 / 9.7 |
| `json` time / peak MiB | 1.00 / 164 | 0.77 / 171 | 0.71 / 171 |
| server: held after its big requests, MiB | 17–21 | 30.8 | 6.1 |

- **Faults.** On Windows `frame_systems` took 1.57 million faults in 600 frames under 0.4
  and 12.7 thousand on the stack, its frame p50 / p99 12.1 / 71.7 ms against 9.8 / 61.5
  (D-0156). A build that gives everything back at every region's end brings its faults back
  (5 thousand to 307 thousand on Linux) and its time back to the heap's, 3.91 s to 4.28
  against the heap's 4.25 (D-0156): on that program the stack's whole gain is faults.
- **Address space.** 16 GiB a thread for the stack and 16 GiB more once it needs a slot
  (8 GiB before T-0522); 8,191 stacks fit in 128 TiB, 4,095 with their slots, and a thread past what fits runs on heap chunks (section 7).
  Up to four released reservations are kept (section 6).
- **No memory-over-speed mode** (D-0156's point 3). Measured on Linux, giving everything
  back at every region's end runs the server 45% slower (2.43 s to 3.51) for a peak of
  25.5 MiB instead of 31–37, and the default already holds less than Rust's 13.0 MiB
  after a burst.
- **Open on Windows** (T-0480): D-0156's Windows run came before seven changes measured on
  Linux only (the small-page prefix, the discard, the 64 KiB margin, the kept reservations,
  the chunk tested before the slots, the heap fallback, 16 GiB and 8 slots), none compiled
  with `cl` for a benchmark yet. `json`'s parse was slower than 0.4's on the i7-7700 since
  the stack: its pages faulted at twice the cost of `malloc`'s, until they came from
  placeholders (section 8, T-0509).

## 10. Invariants, and the tests that hold them

A change to any of the above must keep these:

1. **Where memory comes from changes nothing a program prints.** `regions_change_nothing`
   in `crates/dz/tests/run.rs` runs every `tests/run` program again with `DZ_REGIONS=0` and
   expects its `expected.txt`; the stack's own tests print only `true` lines, true where
   their rule does not apply, with the numbers on stderr.
2. **No block is handed out twice or copied short.** `region_reuse` and
   `region_large_reuse` sum every value back; the sanitizer runs (below) report a reuse
   AddressSanitizer can see.
3. **The checking build gives every allocation its own heap block, and memory tracking has
   no slots, holes or discards**, so the tools see every block and every stale read.
   `every_program_is_clean_under_sanitizers` (regions on and off),
   `released_memory_is_caught_under_sanitizers`,
   `threaded_programs_are_clean_under_thread_sanitizer`: CI's `sanitizers` job, with
   `--ignored`. `region_arena` prints reuse, so it runs clean under the check and prints
   its `expected.txt` without.
4. **What the stack keeps is counted in endings, never timed.** By construction; no test.
5. **`alloc` stays a size test and a bump**, and `in_chunk` comes before the pool is read
   (section 8). Held by the benchmarks only.
6. **A failed reservation falls back to heap chunks, never panics.**
   `regions_run_without_their_stack` (Linux only) runs eight region-heavy programs under
   `ulimit -v 4194304` and expects what they print uncapped. **A full stack falls back
   too**: `regions_run_past_the_end_of_their_stack` fills one of 4 MiB (T-0883).
7. **A thread's end gives back its stack, and the runtime keeps at most four
   reservations**: `foreign_thread_regions`.
8. **The runtime's C is warning-clean** on clang, gcc and `cl /W4` (`CLAUDE.md`, invariant
   7): the natives are in every program.

The retention rules, each a line of `tests/run/region_stack` or another program's
`expected.txt` (T-0477, which says what each was seen to fail against):

| Rule | Test, and its line |
|---|---|
| A one-off site gives its memory back (section 3) | `region_stack`: "a one-off site gives it back" |
| A recurring site keeps it | `region_stack`: "a recurring site keeps it" |
| Two recurring sites that share a slot each keep it, `SCOPE_SITE_PROBES` | `region_stack`: "two recurring sites in one slot keep it" |
| A region that grows under another grows on the heap (section 2) | `region_stack`: "a region grown under another leaves its memory free" |
| A small block takes a hole once its chunk is full (section 5) | `region_stack`: "a long-lived region reuses the boxes it frees" |
| A list refilled with blocks of every size keeps its region the size of what it holds, and no block is given out twice (section 5) | `region_refilled`: every line |
| The decay, `SCOPE_DECAY` | `region_stack`: "a spike is kept through 15 small endings", "and given back at the 16th" |
| An array that must move goes to a slot, once (section 4) | `region_stack`: "a list past 64 KiB moves once" |
| Arrays in slots start at different offsets modulo 4 KiB (section 4) | `region_stack`: "arrays in slots start apart" |
| The last allocation grows in place past 16 KiB (section 2) | `region_arena`: "into large true" |
| A big array in a long-lived region grows in a slot, so a list rebuilt every frame stays bounded (section 4) | `region_stack`: "a long-lived region keeps a list rebuilt every frame bounded" |
| In a region that recurs and holds a big hole, a big array grows in a slot, so a queue taken every frame stays bounded (section 4) | `region_stack`: "a recurring region keeps a queue taken every frame bounded" |
| A one-off region's big holes give their pages back, `SCOPE_DISCARD` (section 5) | `region_stack`: "a one-off map holds its last table", and "a recurring map keeps its holes" |
| A page of the web asks the system for none of this (section 8) | `a_page_with_a_large_list_says_nothing_of_its_memory` in `crates/dz/tests/run/web.rs`, and `every_program_runs_on_the_web`, which fails a program Emscripten warns of |
| A shared region, grown by sixteen threads at once, holds what each built and frees it all (section 11) | `shared_region`: every line |
| Blocks that go from lane to lane are never given out twice (section 11) | `shared_lanes`: its line |
| A shared region that threads wait for has lanes, and is as small as what it holds (section 11) | `a_contended_shared_region_has_lanes` in `crates/dz/tests/profile.rs` |
| Two regions used in turn hold no more than two values, whatever their sizes (section 13) | `region_refilled`: "a value replaced" |
| Nothing but the local holds what is in them as it is assigned (section 13) | `two_regions_in_turn` and `taken_before_replaced`, which print freed memory or end when the check is taken out |
| A thread's stack goes as it ends, on a thread C started (section 6) | `foreign_thread_regions`: "address space kept", "memory kept" |
| The kept reservations, `DZ_PAGES_CACHED` | `foreign_thread_regions`: "reservations kept under three stacks" |

`region_stack` reads what the system says the process holds, through a C library of its
own (`native/memory.c`): the resident set on Linux, the commit charge and working set on
Windows, the physical footprint on macOS (T-0482). Under ThreadSanitizer and
AddressSanitizer, whose shadow of a page stays resident, the lines that see memory given
back hold vacuously (T-0477).

## 11. Shared regions

A region is grown by its own thread only: its memory is that thread's stack, slots and kept
chunks. So what another thread may grow, and would otherwise be in a region, is in the
**shared region** of the same scope instead (spec §22.6, D-0161, T-0521): a `SharedArena`,
declared in the scope beside its region by `open_shared` in `crates/dz_c/src/lower.rs` and
dropped after every value in it, as the region is. Placement marks such a site
`Decision::Shared` (`crates/dz_flow/src/placement.rs`); a scope with none has no shared
region.

Its memory is the heap's, never a thread's stack, so which thread allocates or frees does
not matter. Every operation holds a lock, which a thread sleeps on if another has it; the C
heap is asked for a big block with none held.

- **Small blocks**, under `SHARED_BIG` (64 KiB), are rounded up to their class's size and bumped
  from chunks `malloc`ed from `SHARED_CHUNK` (64 KiB), each twice the last up to
  `SHARED_CHUNK_MAX` (1 MiB). The classes are the multiples of 16 up to 128 and four to each
  doubling after that, and every block of a class has the class's size. Freed, a block moves the
  bump back if it was the last, or is kept for the next of its class. A kept one is looked for before any is
  bumped, and before the last is grown in place: a name grown letter by letter would otherwise turn
  each small block into a bigger one, and the region would grow for as long as names are made
  (T-1632; classes were one a bit width, a block was taken for a smaller one and freed as that,
  and a program that remade its names every round held 228 MiB after 3,000 of them, and now 1).
- **Lanes** (T-1632). Once threads have waited `SHARED_WAITS` (64) times for the lock, the region makes
  `SHARED_LANES` (32) lanes, and the small blocks of a thread are from the one its number picks. A lane has a lock of its own, its own kept
  blocks and its own chunks, from `SHARED_LANE_CHUNK` (4 KiB) to `SHARED_LANE_CHUNK_MAX`
  (256 KiB), so threads meet only where more than 32 of them ask at once. A block freed goes to the
  lane of the thread that frees it, whoever made it. What a lane has over a batch of a class, `SHARED_BATCH`
  (8 KiB), it gives to a central list (`SharedBatches`, under a third lock), and a lane with none of a
  class takes a batch from there before it bumps: one thread may make what another frees for as long
  as the region lives. What the region had before it had lanes is divided between the first
  lane and that list. A region nobody waits for never has any, and is as it was.
- **Big blocks** are a `malloc` each, of the size asked, behind a 32-byte header (the blocks
  before and after it, its capacity). Freed, a block is kept, its pages with it, for the
  next big block it holds: a list rebuilt every frame takes the same memory every frame,
  where the heap gave a 2 MB block back and faulted a fresh one in (T-0525). A block asked
  for new takes a kept one at most twice its size (`SHARED_NEW_SPARE`), and one growing
  past its capacity a kept one at most four times (`SHARED_GROW_SPARE`), the smallest that
  fits; else it grows by the heap's `realloc`. The block a growing one leaves goes back to
  the heap, not to the kept lists, so an array that doubles leaves no ladder of 64 KiB,
  128 KiB, ... blocks held to the scope's end (T-0539).
- **The scope's end** frees every chunk and every block, held or kept.
- **The checking build and memory tracking** give every allocation its own `malloc`, freed
  when it is freed, so the tools see each one.

What it costs: the langbench ECS with its world lent to its systems' blocks ran 0.578 s on
the heap and 0.450 s in a shared region, with page faults 184,714 to 15,056 and peak commit
35.0 to 50.1 MiB (Windows, D-0161). That held more because it gave nothing back before its
scope ended and rounded big blocks up to a power of two; since T-0539 the same program holds
40.2 MiB serially and 34.4 with its systems in `parallel`, where the heap held 34.9 and 37.6.
With one lock, a program whose threads each took a small block now and then spent its time waiting:
twenty parts that made eight million short lists and kept one name in eight of them ran 1,613 ms,
waiting 478,000 times, where the heap ran 682. With lanes it runs 278 ms and waits under 300 times; the
same program in Rust runs 726 ms, and in C++ 1,211 (T-1632, Windows, clang).

## 12. The thresholds, and what holds each

Every number the allocator was tuned by, and what notices when it is wrong (T-0554,
2026-12-10, Linux). Each was changed in turn, to a quarter and four times its value or to
"off", in a build of its own: first against the memory programs of `tests/run` (eighteen,
`region_stack` among them), then, where no test noticed, through `tools/bench_ab.py` against
the bench suite, `ecs_frames`' forms included. "Held by a test" means a test fails; "by a
benchmark", that only the gate shows it; "nowhere here", that neither moved, on this system.

| Threshold | Value | Held by | What moved |
|---|---|---|---|
| `SCOPE_BIG` | 64 KiB | a test | 256 KiB or never: `region_stack`'s "a list past 64 KiB moves once". 16 KiB: nothing |
| `SCOPE_SLOT` | 256 MiB | a test | 16 MiB: `region_stack` |
| `SCOPE_DECAY` | 16 | a test | 2 or a million: `region_stack`'s two decay lines |
| `SCOPE_SLOT_STAGGER` | 576 | a test, at 0 | 0: "arrays in slots start apart". 64: nothing, though T-0526 chose nine cache lines so 64 arrays share no set |
| `SCOPE_DISCARD` | 256 KiB | a test, when off | off: "a one-off map holds its last table". 64 KiB or 1 MiB: nothing. Windows, off: `words` 28.6 to 34.4 MiB; `json`, `parse_then_build` and `ecs_frames` the same time and faults (T-0480) |
| `SCOPE_SITE_PROBES` | 8 | a test, again | 1: nothing at first. T-0495 had moved `region_stack`'s two sites out of one slot on 2026-12-09, so the line printed `true` with the rule broken. Fixed here; `dz_c`'s `region_sites` test now fails when they part |
| `SCOPE_SLOTS` | 64 | a benchmark | 8: `ecs_frames fresh alone` 10.2 to 45.2 MiB, 11% slower; the other region forms 1 to 3 MiB more |
| `SCOPE_SPARE_UP` | 2 | a benchmark | 0: `words` 27.7 to 29.1 MiB, 15% more faults |
| `SCOPE_LARGE` | 16 KiB | a benchmark | never (no big block looks for a hole): `words` 1.2 MiB more. 4 KiB or 64 KiB: nothing |
| `SCOPE_SMALL_PAGES`, for the stack | 4 MiB | a benchmark (Linux) | 0: 1.5 to 4 MiB more for every small program (`short_threads` 2.0 to 6.1), fewer faults for the big ones |
| `SCOPE_SMALL_PAGES`, for a slot | 4 MiB | a benchmark (Linux) | 0: `ecs_frames` with its world in a region, 10 to 39 MiB (T-0551) |
| `SCOPE_SPARE_WALK` | 8 | a benchmark, weakly (Windows) | Linux, 1 or 64: nothing. Windows, 64: nothing; 1: `short_threads` 1.17x and `frame_systems` 1.07x, then 1.04x and 1.04x over 11 runs, no memory or fault moving. The walk stays (T-0480) |
| `SCOPE_COMMIT`, `SCOPE_MARGIN` | 1 MiB, 64 KiB | nowhere here, on Windows either | Linux: nothing, committing is free. Windows, a quarter or four times each, on `short_threads`, `frame_temps`, `json`, `expr`, `frame_systems`: nothing past 3%, the same peak and faults. T-0517's gap came from committing the whole MiB at once; since its fix the stack commits doubling from the margin, so neither moves a small thread (T-0480) |
| `SCOPE_SLOT_STEP`, `SCOPE_SLOT_GROWTH` | 64 KiB, 4 | nowhere here, on Windows either | Linux: nothing. Windows, 16 or 256 KiB, a whole or a sixteenth more: nothing in `ecs_frames`' six forms (T-0480) |
| `SHARED_GROW_SPARE` | 4 | the langbench ECS (Windows), outside the suite | 64: nothing in the suite. The langbench ECS serial run on Windows: 2 is 10% slower at 37.7 MiB, 64 is 45.6 MiB, 4 is 0.425 s at 40.7 MiB, as T-0539 measured (T-0480). Its parallel run moves with none |
| `SHARED_NEW_SPARE` | 2 | nowhere here | 64: nothing. Windows, 1 or 8: nothing in `ecs_frames` or the langbench ECS. T-0539 set it against a block taking any kept one, which no program here does |
| `SHARED_WAITS`, `SHARED_LANES` | 64, 32 | a test, when there are none | no lanes: `a_contended_shared_region_has_lanes` fails. Other numbers were not tried (T-1632, Windows) |
| `SHARED_LANE_CHUNK`, `SHARED_LANE_CHUNK_MAX`, `SHARED_BATCH` | 4 KiB, 256 KiB, 8 KiB | nowhere | not varied (T-1632) |
| `DZ_PAGES_CACHED` | 4 | nowhere here | 1: nothing; `short_threads` runs one thread at a time, so one kept is enough. `foreign_thread_regions` holds only that at most four are kept |
| `SCOPE_NOTED` | 16 | nowhere here | 1 or 64: nothing; it is the heap fallback's, which the bench suite never reaches |
| `SCOPE_SITES` | 512 | nowhere here | 16: nothing; no program here has more than a few dozen sites (T-0555) |
| `SCOPE_CHUNK`, `SCOPE_STEP` | 64 KiB, 16 KiB | nowhere here | a quarter or four times: nothing past noise |
| `SHARED_CHUNK`, `SHARED_CHUNK_MAX` | 64 KiB, 1 MiB | nowhere here | 4 KiB; 64 KiB or 64 MiB: nothing |
| `OWNER_CHUNK`, `OWNER_LARGE` | 4 KiB, 16 KiB | nowhere here | 256 B or 64 KiB; 1 KiB or never: nothing |

What it says:

- **Six thresholds are held by a test, and only by one program**, `region_stack`, and three
  of them only at an extreme: `SCOPE_SLOT_STAGGER` at 0, `SCOPE_DISCARD` when off,
  `SCOPE_BIG` when larger. A value halved is seen by nothing.
- **Five are held only by the benchmarks**, which nothing ran before a change until T-0553's
  gate. Two of them are Linux's huge pages, and the gate's `ecs_frames` forms are what show
  `SCOPE_SLOTS` and a slot's small pages.
- **Seven were thought to matter only on Windows or on a path the suite does not take**
  (the heap fallback, threads that overlap, the langbench ECS). T-0480 ran them on Windows
  on 2026-12-11 (i5-13500, clang 21.1, each against the same `dz` unchanged). Only
  `SHARED_GROW_SPARE` is held, by the langbench ECS, which is not in the suite. The commit
  sizes and the slot steps moved nothing on Windows either.
- **The rest change nothing within four times their value**: constants a program does not
  feel, which need no defending. `SCOPE_SPARE_WALK` is the one of them that is code, a loop
  in `take_big_spare`. On Windows the walk cut to 1 was marked slower twice, on
  `short_threads` and `frame_systems`, with nothing else moving. That is probably noise or
  code layout, since neither program was seen to take the walk, but removing the walk was
  not shown to be free, so it stays.
- **Two are cliffs**, not slopes: a 65th array past 64 KiB, or a 513th recurring site, falls
  back to exactly what the threshold was sized against, chunks doubling by bumping (T-0522's
  604 MiB) or a region giving its memory back every frame (T-0490's 612,155 faults). T-0555.
- **Three rules were numbers in code, not named**: the decay's seven eighths, `grow_slot`'s
  quarter, and `slot_start`'s `% 4096`, which is `SCOPE_SLOT_STAGGER_MAX`; and the 4 MiB of
  small pages was written twice, in C for a reservation and in Dazzle for a slot. Since
  T-0556 they are `SCOPE_DECAY_EIGHTHS`, `SCOPE_SLOT_GROWTH`, the stagger's maximum, and one
  `SCOPE_SMALL_PAGES` the pool applies to both.

## 13. Two regions used in turn

A local whose value is replaced whole on every pass of a loop, `level = next_level()`, gains nothing
from one region: each value would be freed block by block, as holes (section 5), which T-0398 measured slower than the heap. It has two
(spec §14.6, T-0398): a `TurnArena`, declared in the local's block by `open_turn` in
`crates/dz_c/src/lower/regions.rs` and dropped after the local. `next` gives the one the local's value is not in, which is where a site
placed there (`Decision::Turn`) builds. After every whole assignment to the local, and the drop of what it replaced, `turn` empties the
one the old value was in, and the two change places. An assignment of a value made elsewhere, on the heap or in no memory at all, turns them
too.

- **Neither is on the region stack.** The two are emptied in turn, so each would keep the other from coming
  down, and the stack would climb by a value a pass: a prototype on it reached 252.7 MiB where the
  heap took 4.6. Their site is `SCOPE_IN_TURN`, 2, by which `grow` knows them; `ended` is never
  told of them, so they change nothing the stack keeps.
- **Their first chunk is `SCOPE_TURN_CHUNK`, 1 KiB**, and each after it twice the last: a local may be
  one short text. Every other region's first heap chunk is 64 KiB.
- **Emptied, a region keeps its current chunk**, the biggest it took, so that a loop over values of one size takes nothing more from the
  heap. Its other chunks and its slots go back to the thread's pool (`ScopeArena::empty`). When what was in it filled less than a quarter of a chunk
  past 64 KiB, that goes too, and one big value does not hold its memory through the small ones after it.
- **Memory tracking and the checking build** keep nothing: each emptying is a release, so what
  was in the region is overwritten with `0xDD`, or freed block by block for AddressSanitizer to see.

What may be built there is the region check's to say (`docs/soundness-ties.md`, A4). A local that another thread is lent keeps the heap.
