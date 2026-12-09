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

## Questions for the user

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
