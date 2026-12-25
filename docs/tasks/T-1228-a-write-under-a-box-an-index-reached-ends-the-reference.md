---
id: T-1228
title: A write under a `Box` an index reached ends the reference to its whole value
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

**Medium.** Found by the audit of ownership and memory of 2026-12-24 (MO-09). `if let &mut u = units[0]`, `units` a `List<Box<Unit>>`,
then `u.name = String("Bob")` and `u.name` was `DZ0413`: the write was a kill of `units[*]@value` whole. Of a box in a
local or a field it kills `u.name@text` alone. The same of an array of boxes, of `&mut units[0] or return`, and
of `replace`, `take` and `push` through `u`.

`box_handle` places a box's value exactly, `b.m_ptr@[*]`, where the box is a local or a field; any other place was the guard's
`ptr()`, a result with no `in`, so anywhere in the box.

**Done** (2026-12-25): an element of an array, and of a container by its `Index`, is a place like the others. The box is
evaluated once, inside the guard's call, and what it came to is read from there; before, a second time.

No program refused before for a real mistake is accepted. Nineteen that must be refused were tried: the box
written, null, moved, the list cleared, assigned, popped, a row of a list of lists cleared, a view of the old text.
They found T-1233, a hole that was there already.

Tests: `tests/run/box_elements`, refused before in six places, and `tests/errors/box_elements_outlived.dz`.

## Where the code is

| What | Where |
|---|---|
| which boxes are places | `crates/dz_flow/src/ties/body/handles.rs`, `box_receiver`, `box_handle` |
| a guard | `crates/dz_flow/src/ties/body/exprs.rs`, `ExprKind::Guarded` |
