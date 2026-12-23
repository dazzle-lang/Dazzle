---
id: T-0915
title: `words(text)[1]` is refused as a view of the list, though it is a copy of the view in it
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-22
---

Found on 2026-12-22, doing T-0910: for `fn words(s: &str) -> List<&str> in s`, `let w = words(t)[1]` is `DZ0407`, "keeps a view into a `List<&str>`". `w` is the `&str` that was in the list, which points into `t`. `let w: &str = words(t).first() or return` is accepted, and right.

Since T-0910 the ties check ends each such value itself, so `DZ0407` (`viewed_temporary`, `crates/dz_flow/src/lib.rs`) may only be needed for its wording: where the ties check finds the view alive, it should say nothing.

## Done (2026-12-23)

`w` is the `&str` now (r353). An index gives a `&` to the element, and a `let` with no type took
the element's type without saying in the tree that it read it out, so the ownership checks saw a
reference into the list. `view_read_out` (`crates/dz_check/src/check/for_loop.rs`) writes the read,
for a `let`, an arm's value, a method's receiver and an operand, where the element is a view.
`viewed_temporary` stops at a view read out of a part of the temporary, and the ties check follows
a receiver to what it views (`call_inner`). Where the text dies too, `DZ0413` names the text.

**Found on the way: safe code read a wrong value.** On a `let mut` list of references, `let x =
xs[0]` bound the address of the list's slot as though it were the reference, `int32_t* x =
index_mut(…)` with an `int32_t**`, and `x` printed garbage. A C compiler only warned. The read
above cures the `let`; `coerce` (`crates/dz_c/src/lower.rs`) also dereferences wherever C holds the
value one pointer deeper than is wanted. And `-n`, `!b` and `~u` of a reference were refused,
though `n + 1` was read (§5.2).

Tests: `tests/run/views_in_containers`, `tests/flow/container_of_views.dz`.
