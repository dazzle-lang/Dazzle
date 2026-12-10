---
id: T-0521
title: lends says which places another thread may grow, so what a block only writes in place stays in its region
milestone: none
status: done
kind: design
area: concurrency
---

**Done, 2026-12-10: lent memory goes to a shared region** (the user's call, D-0161, r252),
which answers this task's question another way: what is lent no longer goes to the heap, so
whether `lends` says exactly what other threads may grow matters little, and the clause stays
as it is. The proposal below is kept as it was put; "Decided and built" at the end of it says
what was done.

## The problem

`lends p` does two jobs today. It keeps a caller from giving the function anything else that
reaches `p` (DZ0434), since another thread writes it. And it moves what the caller gives as
`p` to the heap wherever the function's `kills` clause says it may grow, since a region is
grown by one thread only. The second job reads the function's `kills`, which says what the
function may grow on *any* thread, its own included. So a function that grows the world on
its own thread and only writes values in place on the others puts the whole world on the
heap.

An ECS benchmarked against Odin, Goose and Valk outside this repository met it. Its systems
are stored as one function type. `spawner` needs `kills w`, and `physics` runs four systems
at once, each given only its query:

```dz
fn physics(w: &mut World) kills w lends w {
    parallel {
        movement(w.query<&mut Velocity, &mut Position>())
        burn(w.query<&mut Burning, &mut Health>())
        age(w.query<&mut Lifetime>())
        reload(w.query<&mut Weapon>())
    }
}

let mut systems = List<fn(w: &mut World) kills w lends w>()
```

The four calls kill nothing: a query writes component values in place, and nothing reached
through it can grow a storage. But the stored type says `kills w lends w`, `World::run` calls
every system through it, and so `main` builds the world on `Allocators::Global()` (checked
in the generated C). Before the `parallel` block was added, and with only `physics`'s
`lends` removed, `main` built it in its region. Every list made for the world follows it:
the snapshot system's 55 000-entry list, built each frame to be stored as a resource, grows
by C `realloc` on the heap.

Whether that costs time depends on T-0522: with the world in a region, growing the list got
as cheap as `reserve` made it (82 ms over 200 frames against 140), but freeing last frame's
lists got dearer by the same amount. The heap is not the problem here; the placement being
decided on more than the threads can do is.

## What could change

The block's calls already say what they grow: each call's own `kills`, as the checker knows
for the `parallel` rules (§22.8). So a function's lending could carry what the threads may
grow, separately from what the function grows itself. Two shapes, syntax placeholder:

1. **`lends` takes ties, as `kills` does**: `lends w@[Storage<Velocity>]`, or `lends w@*`
   for "written, never grown". The heap placement follows the `lends` paths only; the
   keeping-apart rule (DZ0434) still covers all of `w`. `physics` would say
   `kills w lends w@*`, or nothing grown.
2. **Writing and growing split into two clauses**, say `lends w` for written on another
   thread and `lends grows w.x@items` for grown there; placement reads only the second.

Either way a body is checked against its clause as now (DZ0425, DZ0426), `dz fix` writes
it, and a function type carries it (DZ0428).

## Looked into on 2026-12-10: a third way, a shared region

The user's view: lent memory should not go to the heap at all; the heap has no advantage
for it but needing no new runtime code. What was found, and an option that answers it.

**What goes to the heap today** (`dz placements`, a `World` of two lists made in a function):

| The world is | Its lists |
|---|---|
| changed in place by a `parallel for` in the function itself | region |
| given to `fn tick(w: &mut World) lends w`, which kills nothing | region |
| given to `tick` through a stored `fn(w: &mut World) kills w lends w`, as a list of systems | heap |
| given to a block where one call grows `w.names` and the other writes `w.units` in place | heap, both lists: a bug, T-0529 |

So changing values in place already stays in the region; the heap comes from a `kills` that
says something may grow, and the stored type here says it for every system in the list.

**Why it is the heap.** A region is grown by the thread that made it, and only that one.
Its allocation goes through `SCOPE_POOL`, which is per thread: its stack, its slots, its
kept chunks (`ScopeArena::grow`, `alloc_slot`, `ScopePool::take`). A worker growing a list
in `main`'s region would extend its own stack and slots for a region `main` releases, so
not even a lock around today's region would do. Before `lends`, r151 locked every region
allocation while a block ran, checked at run time, and cost up to 8% in programs that ran
no block (D-0119). `malloc` is safe across threads, so the heap took what is lent.

**The option: a shared region.** One more region for a scope that lends something, opened
and ended with its ordinary region. Placement puts there what it now puts on the heap for
being lent; everything else in the scope stays in the ordinary region, so only lent
containers pay.

- Each thread that allocates in it has a **lane**: a current chunk it bumps through and its
  own holes. A lane takes a lock only to take a new chunk, never on the common path: the
  per-thread buffers of mimalloc's heaps and the JVM's TLABs.
- Its chunks come from the heap, as a region's may (docs/memory.md section 7), not from any
  thread's stack or slots, so which thread grows what does not matter.
- It ends with its scope, all at once, as any region does. What a frame frees becomes holes
  the next frame takes, so its pages are not faulted in again, the heap's cost on Windows
  in T-0525 (a fresh 2 MB block a frame).
- Chosen when the program is compiled, as now: a program with no block pays nothing,
  unlike r151.

With it, this task's question mostly goes away: if lending too much costs a lane in a
region and not the heap, whether `lends` says exactly what other threads may grow matters
little, and the clause can stay as it is.

**Open, if it is taken.**

- It refines D-0119's "callers put it on the heap": the user's call.
- Big arrays cannot use a thread's slots, so they grow by doubling heap chunks, and the
  array outgrown is a hole.
- Which rule gives a freed big block's pages back (T-0522's discard) holds for it.
- New runtime code in `std/memory` (`ScopeArena`, `ScopePool`) and `dz_c`'s `open_region`,
  with tests under ThreadSanitizer (CI's `tsan` rows).
- Speed is to be measured, not assumed: `ecs_frames` with its world in a region ran 0.246 s
  against the heap's 0.224 (T-0526), partly T-0522's question. The case for it is that lent
  memory has a home in its scope (regions are the architecture); a prototype in
  `ecs_frames`, against the heap, is the first step.

## Decided and built (2026-12-10)

Prototyped behind a switch and measured; the user then chose it ("yes, it should go to shared
region"), and it is the rule, with no switch. It is simpler than the design above: **one
lock**, no lanes.

- **`SharedArena`** (`std/memory/shared_arena.dz`): every operation takes a spin lock, an
  atomic word. Small blocks, under 64 KiB, are bumped from chunks `malloc`ed from 64 KiB,
  doubling up to 1 MiB; freed, they are kept by size class, or move the bump back if last.
  A big block is a `malloc` of its own, rounded up to a power of two; freed, it is kept with
  its pages for the next of its class, and `realloc` grows it in place while it fits. All of
  it goes back to the heap when the scope ends. Under memory checking every block is its own
  `malloc`, freed at once.
- **Placement**: a site whose value is lent, and which would otherwise be in a block's
  region, is in that block's shared region (`Decision::Shared`; `dz placements` says "shared
  region: `main`, lent to another thread"). That is what a `lends` function is given, what a
  `parallel for` grows, and what a `parallel` block's call is lent `&mut`. A lent site that
  would be a result, a home or an arena keeps the heap, as before.
- **`dz_c`**: a block with shared sites declares a `SharedArena`, dropped last, as
  `open_region` does a region.

**Measured on the prototype** (whole process, median of 10, Windows, clang, Goose's same
program for scale):

| Program | Heap (today) | Shared region | Goose |
|---|---|---|---|
| langbench ECS, serial | 0.578 s | 0.450 s | 0.367 s |
| langbench ECS, `parallel` systems | 0.473 s | 0.419 s | |
| `ecs_frames` | 0.276 s | 0.222 s | |

| Program | Page faults, heap → shared | Peak commit, heap → shared |
|---|---|---|
| langbench ECS | 184 714 → 15 056 | 35.0 → 50.1 MiB |
| `ecs_frames` | 90 040 → 5 285 | 12.1 → 18.2 MiB |

The time is the faults: the heap gives a 2 MB block back and takes a fresh one every frame
(T-0525), and the shared region keeps it. The memory is what it keeps: a big block is never
given back before the scope ends, and a power of two holds up to twice what was asked, so a
long-lived scope such as `main`'s holds its peak. T-0522's discard rule for large holes would
bound it, if that is wanted.

**Tested**: both ECS programs print the same checksum. `tests/run/shared_region` has sixteen
threads of a `parallel for` grow lists in one shared region at once and checks each sum
against the same work on one thread, and two lists lent to a `parallel` block grow at once;
it runs plain, tracked and with regions off, and CI's `tsan` job runs it under
ThreadSanitizer, which this Windows machine cannot. The three placement tests that pinned the
heap now pin the shared region: `what_is_lent_to_a_block_is_built_in_a_shared_region`,
`what_a_parallel_for_grows_is_built_in_a_shared_region` and
`what_a_parallel_call_is_lent_is_in_a_shared_region`.

**Still the heap**, each by its own rule: what a pass of a `parallel for` makes ("made in a
pass"), what a `parallel` call is given by value, and lists pushed into a lent container on
every pass of a loop ("stored on every pass of a loop"), lent or not.

**Left for later**: per-thread lanes in place of the lock, if a contended program shows it
costs; giving a long-lived shared region's big free blocks back, as T-0522's discard does for
a region, if its peak matters.

## The questions as they were put

- Whether lent memory goes to a shared region (above) rather than the heap: **yes**, D-0161;
  so the questions below were not taken up.

- Whether placement should follow what other threads may grow rather than what the
  function may grow, at all.
- One clause with ties, or two clauses.
- What a function type says when its functions differ: the list above would need its
  narrowest common clause, and `spawner`, which lends nothing, already fits any.

## Where the code is

| Piece | Location |
|---|---|
| The rule | spec §22.12, `docs/spec/22-threads.md`; D-0119, D-0129 |
| Whether a body lends anything, so the tie walk runs | `crates/dz_flow/src/placement.rs`: `lends_anything` |
| A lent local placed on the heap | `crates/dz_flow/src/placement.rs`: `escape_of_all` ("lent to another thread"), `cx.lent` |
| What a body lends, from the tie walk | `crates/dz_flow/src/ties/body.rs`: `record_lends`, `lend_to_thread`, `lend` |
| The clause checked against the body (DZ0425, DZ0426) | `crates/dz_flow/src/ties/report.rs`: `codes::LENDS_NOT_DECLARED`, `LENDS_NEVER_HAPPENS` |
| A function fitting a function type's `lends` (DZ0428) | `crates/dz_check/src/check.rs`: `codes::LENDING_FN_AS_VALUE` |
| The tests that hold the rule | `crates/dz_flow/tests/placement.rs`: `what_is_lent_to_a_block_is_built_in_a_shared_region` and the two beside it; `tests/run/shared_region` |
| The arena | `crates/dz_project/src/std/memory/shared_arena.dz`, listed in `STD_SOURCES` (`crates/dz_project/src/lib.rs`) |
| The placement | `crates/dz_flow/src/placement.rs`: `Decision::Shared`, `Placed::Shared`, `BodyPlacement::shared_blocks`, `Cx::proposing` and `lent_seen`, the `shared` set in `place_body`, `fate_as` for a `parallel` call lent `&mut` |
| The codegen | `crates/dz_c/src/lower.rs`: `open_shared`, `shared_name`, `Placed::Shared` in `call_placement` |
