---
id: T-1227
title: What a method, a constructor or an associated function writes through an `Rc` it is lent is not seen
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

**Critical.** Found by the audit of ownership and memory of 2026-12-24 (MO-02). `tool.rename(&rc)`, inside `if let &n = rc`,
wrote the value and freed the text a view of it pointed into, and the view was read after: freed memory. The same
of a constructor and of `Tool::rename(&rc)`; a free function was refused.

`births.rs` gives each argument's birthplaces to a parameter. A method's and a constructor's body has `self`
first among its parameters, which was counted as an argument, so each went to the parameter before its own and the
last had none. A function of a type with no receiver was among the bodies whose callers are all known, and its
calls were not.

**Done** (2026-12-25). It accepts nothing more: a view is ended where it was not. A handle of another value still ends
nothing.

Tests: `tests/errors/rc_written_by_a_method.dz`, seven shapes, six of them accepted before (all but the write through what `Tool::make` returned), and its pair
`rc_written_by_a_method_elsewhere.dz`. Tried besides, all right: twenty-two more shapes (two levels of base
constructor, an assignment through `&mut Rc`, a default that is another parameter, a closure, a generic
method, recursion, a variadic).

## Where the code is

| What | Where |
|---|---|
| arguments to parameters | `crates/dz_flow/src/births.rs`, `Walk::call`, `called` |
| what a kill through a handle ends | `crates/dz_flow/src/ties/body/handles.rs` |
