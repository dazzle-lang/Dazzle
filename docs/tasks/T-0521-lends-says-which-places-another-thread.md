---
id: T-0521
title: lends says which places another thread may grow, so what a block only writes in place stays in its region
milestone: none
status: open
kind: design
area: concurrency
---

**A proposal, for the user to decide (2026-12-09); nothing is built.** It would refine
D-0119 and D-0129 (spec §22.12), not reverse them.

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

## Questions for the user

- Whether lent memory goes to a shared region (above) rather than the heap; if it does, the
  questions below matter far less.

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
| The test that holds today's rule | `crates/dz_flow/tests/placement.rs`: `what_is_lent_to_a_block_is_built_on_the_heap` |
