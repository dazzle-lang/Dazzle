---
id: T-0439
title: Two pushes through one view of a type's part are refused
milestone: M19
status: dropped
kind: feature
area: checker
---

**Dropped 2026-12-06, the user's call:** the refusal is right, and stays. A view a function
returns `in self` or `in self@[T]` may be anything inside that memory (spec §22.8), so a change
inside it ends the view. An ECS does not grow a component's contents while a query walks it:
a system records what to change in a command buffer and the buffer is applied once the walk is
over. T-0286 is the same question, dropped with it.

**Found by T-0284 on 2026-12-06.** With `Store` as in `tests/run/keyed_parts` (`tie @[T] =
m_sets[T]`, `part<T>(&mut self) -> (&mut T)? in self@[T]`):

```dz
if let &mut fs = store.part<List<f32>>() {
    fs.push(1.5)
    fs.push(2.5)     // DZ0413: points into `store@[List<f32>]`, killed by the first push
}
```

It fails closed, so it is a limitation and not a hole. The same with `TypeMap::get_mut`.

**Why.** The result of `part<T>` is a broad view (`Origin::broad`): one that may point
anywhere under its tie, here `store.m_sets.m_entries.m_data`, storage, then the part for
`List<f32>`. `Origin::ended_by` ends a broad view at any kill under its tie, and the push
kills `fs@items`, which is under it: the list's buffer, owned by the value `fs` points at.

**The question before code.** Spec §22.8 holds a body under `in self@[T]` to returning "memory
of `T`'s part and no other". If that may be anything inside the part (an element of the
list, a node of a tree the part holds), the view must stay broad, and refusing the second push
is right in general. If a result `in self@[T]` must be the part's value itself, the view is
narrow, and a kill under it ends it only past a pointer's storage, as for any other place. So
it needs either that rule settled in §22.8 (and the body check of `in self@[T]` held to it),
or a narrower test: a view whose pointee type is the key type and which cannot reach a value of
that type in its own owned memory. A type equal to the key is not proof alone: a `Node` part
may return a `&mut Node` from its own children.

T-0286 (a system growing a list inside a component it walks) is the same shape through a
query's `Item in self`, which is broad for the same reason.

## Where the code is

| Piece | Location |
|---|---|
| A broad view, ended by any kill under its tie | `Origin::ended_by`, `Origin::anywhere` in `crates/dz_flow/src/ties/body.rs` |
| A call's kills applied | `kill_spelt` call in `invoke`'s kill loop, `crates/dz_flow/src/ties/body.rs` |
| What §22.8 says a part-tied result may be | `docs/spec/22-threads.md` (§22.8, "What is said of one type's part is held to that part") |
