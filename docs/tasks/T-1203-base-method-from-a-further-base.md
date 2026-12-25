---
id: T-1203
title: `Base::method(self)` is refused where that base inherits the method
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-02). With `Button : Panel : Widget` and `get` in `Widget`,
`Panel::get(self)` was `DZ0305`, "`Panel` has no member `get`", though `panel.get()` works.

**Done** (2026-12-24). The path is the nearest version of the method that the base named has, its own or one of its
bases', virtual or not, a trait's too. A generic base's method reads with the arguments the receiver gives it:
`Slot::get(self)` in a `Number : Slot<i64>` gave a raw `T`.

**What the spec does not say, and is refused as it was**, now with the base's name in the message: an associated
function, a constant and a method as a value named through a derived type, `Button::make()`, `Button::WIDTH`,
`Button::get` where `Panel` declares them. §7.3 says a call on a value is inherited and is silent on the type's
own names. The help says `Panel::make`.

## Where the code is

| What | Where |
|---|---|
| resolution leaves an inherited name to the checker | `crates/dz_resolve/src/walk.rs`, `check_members` |
| the call | `crates/dz_check/src/check/calls.rs`; `check/trait_calls.rs`, `qualified_base_call` |
| the refusal that names the base | `check/trait_calls.rs`, `a_base_declares`; `check/paths.rs`, `inherited_member` |

Tests: `tests/run/base_method_from_further_up`; `tests/errors/named_through_a_derived_type`.
