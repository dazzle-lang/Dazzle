---
id: T-0286
title: A system cannot grow a list inside a component its query is walking
milestone: M19
status: dropped
kind: feature
area: checker
---

**Dropped 2026-12-06, the user's call:** the refusal is right, and stays. A view a function
returns `in self` or `in self@[T]` may be anything inside that memory (spec §22.8), so a change
inside it ends the view. An ECS does not grow a component's contents while a query walks it:
a system records what to change in a command buffer and the buffer is applied once the walk is
over. T-0439 is the same question, dropped with it.

`for &mut t, &a in query { t.points.push(x) }` is refused (DZ0413, "the loop goes on over memory
its body killed"): a query hands out items tied to itself, so growing an element's own list ends
the query. A system that takes `&mut List<Trail>` directly can. Found attacking placement on
2026-11-28.

**Looked at on 2026-12-06 (T-0284's session): it needs a rule first, the one T-0439 asks for.**
On the ECS benchmark's library, `for _, &mut t, &v in q { t.points.push(v.x) }` is DZ0413, "this
call kills `q[*]`". An item the query hands out is a broad view (`Origin::broad`): `Iterate::get`
is `-> Item in self`, so the item may be anywhere in `q`, and a kill made through it, here
`t.points@items`, is a kill of what it may be in, whole (`Origin::anywhere`, T-0324). The walk
then reads memory its body killed. Narrowing the library's `get` to `in self@items` changes
nothing: the loop reads the item through `Iterate`'s own clause.

A `List`'s elements are not broad, which is why `for &mut e in enemies { e.seen.push(1) }` is
accepted (`tests/run/parallel_for`). For a query's item to be followed the same way, the check
must know it is one element of a storage and not something inside one: the question T-0439
puts for a result `in self@[T]`, whether such a view is the value itself or anywhere in its
memory. Settle that first; then the query's item can be an element of each storage's `@items`.

## Where the code is

| Piece | Location |
|---|---|
| A broad view, and a kill through one made whole | `Origin::broad`, `Origin::anywhere`, `Origin::ended_by` in `crates/dz_flow/src/ties/body.rs`; the kill loop in `invoke` there (`wide`) |
| The query's item | `Iterate for Query` (`get`, `-> Item in self`) in `tests/bench_programs/ecs/libs/ecs/src/query.dz` |
| A list's element, which is followed | `index_origins_at`, and the `Index` arm of `call_inner`, in `crates/dz_flow/src/ties/body.rs` |
