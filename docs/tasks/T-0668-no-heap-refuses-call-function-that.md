---
id: T-0668
title: "`#[no_heap]` refuses a call to a function that returns the local it built, a copy the C never makes"
milestone: none
status: done
kind: bug
area: memory
---

Found growing the roguelike (T-0138, 2026-12-15), marking the window's whole frame
`#[no_heap]`: every call to a function that builds a `List` or a `String` in a local and
returns it was `DZ0437`, labelled on the `return out` as "a copy, built on the heap". The
window's panel (`World::bands_in_sight`), its quests (`World::quest_lines`) and its aiming
mark (`path`) were refused, though `dz placements` puts each of those lists "where the
caller keeps it" and the C builds it straight into the caller's result (`*dz_out`, with the
caller's allocator): no copy is made, on the heap or anywhere. Valid code refused, so a bug.
In thirty lines:

```dazzle
fn evens(n: i32) -> List<i32> {
    let mut out = List<i32>()
    for i in 0..n {
        out.push(i * 2)
    }
    return out          // DZ0437: "a copy, built on the heap"
}

#[no_heap]
fn frame(n: i32) -> usize {
    return evens(n).len()
}
```

**Why.** `no_heap.rs` counts every value taken by value from a place (a local, a field, an
element) of a type whose copy owns memory as a copy, and one placement did not place as a
copy on the heap. A `return`'s value was among them. Placement's own rule
(`copied_by_value` in `placement.rs`) is that a local returned is moved, never copied; the
check did not follow it, so `draw_sparks` was the one function of the game it accepted,
because it calls no function of the game's that builds anything.

**The fix.** A `return` of a local is not a copy to the check, as it is not to placement.
What the local was built in still counts: one placement puts on the heap is refused at its
allocation, as before.

## Where the code is

| Piece | Location |
|---|---|
| What `#[no_heap]` takes as a copy: `by_value`, filled in `stmt` and `expr`, judged in `copies` | `crates/dz_flow/src/no_heap.rs` |
| Placement's rule that a returned local is moved | `copied_by_value` in `crates/dz_flow/src/placement.rs` |
| Accepted: a list and a string built and returned, called from `#[no_heap]` | `labels`, `names` and `joined` in `tests/run/no_heap/src/main.dz` |
| Refused: a returned local placement puts on the heap, made on every pass of a loop | `tests/errors/no_heap_returned_heap_local.dz` |
