---
id: T-1262
title: A clone may free, through an Rc, what it is copying
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-25
---

**Safe code that reads freed memory.** Found by hand, asking what a callback may do to the container it is called from:

```dz
impl Clone for Node {
    fn clone(&mut self, other: &Self) {
        let mut h = other.list.clone()
        if let &mut l = h { l.clear() }      // the list `other` is in
        text = other.text.clone()            // freed
    }
}
```

`xs[0].clone()`, and `xs.clone()` of the whole list, read what was freed. A call that frees what its receiver or an argument
views is refused (`DZ0420`, D-0185), whichever way it does: an `eq`, a `cmp`, a `hash`, a `format`, a `drop`, a closure. A
`.clone()` is no call in the typed tree (`Body::is_clone`), so what it freed ended the views held at that point, and what
was being copied was asked of nobody.

**Done** (2026-12-25). A copy is asked the same as a call's receiver, and is refused with the same error. A `clone` that frees or
grows something else, a log its items share, is accepted as before.

Every other way a container calls the program back was tried, through `Rc`, `Weak`, a base's virtual method, a closure
given to `sort_by`, `filter` and `map`, and an operator: all are refused already, or panic at an index, and none reads freed
memory. An `Eq`, a `Hash` or an order that answers at random loses elements in a map and misplaces them in a sort, and does nothing else.

Tests: `tests/errors/clone_frees_what_it_copies.dz`; `copied` in `tests/run/rc_handles_in_calls`.

## Where the code is

| What | Where |
|---|---|
| a copy whose `clone` frees its source | `copy_frees_its_source` in `crates/dz_flow/src/ties/body/handles.rs`, called by `expr` in `exprs.rs` |
| the same for a call | `freed_through_an_rc` in `handles.rs` |
| what a `clone` writes, by the bodies | `RcWrites::expr_of` in `crates/dz_flow/src/rc_writes.rs` |
