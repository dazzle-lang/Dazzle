---
id: T-1145
title: A function in `frees` given a field, an element or a reference's place frees it twice
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Finding CT-12 of the C interop audit. No `unsafe`, and a double free:

```dz
struct P {
    pub o: own ^mut c::Obj
    pub fn early(&mut self) { c::obj_free(o) }
}
impl Drop for P { fn drop(&mut self) { c::obj_free(o) } }
```

So with `fn kill(o: &mut ^mut c::Obj) { c::obj_free(o) }`, and `c::obj_free(xs[0])` followed by a read of `xs[0]`.

## Built

The table in §15.1: a local is gone; a field of `self` or a `&mut` parameter's place takes another pointer before every way out; a type's
`drop` frees its own fields and elements, each once; from anywhere else it is refused, with `replace(&mut …, null)` as the way.
A reference to the place, or to a value it is in, ends there.

Not followed: a copy of the pointer (T-0378). Refused though right: a second element of an array freed by an index worked out from
a field, `os[self.i]`, in a loop of a `drop`; an element given another pointer at an index that is not a number, and then read.

## Where the code is

| What | Where |
|---|---|
| where the pointer was read, and what that asks | `frees`, `place_of`, `is_own_in_drop` in `crates/dz_flow/src/freed.rs` |
| reads, assignments and ways out | `check_lent`, `fills_lent`, `leaves_freed` there, called by `crates/dz_flow/src/lib.rs` |
| elements, and a loop's next pass | `element_step`, `element_read`, `other_elements` there |
| references to the place | `freed_at` in `crates/dz_flow/src/ties/body/kills.rs` |
| the tests | `tests/c_soundness/c/freed_*.dz` |
