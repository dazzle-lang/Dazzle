---
id: T-1235
title: A closure that kills a static panics the compiler
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

**High**, and older than the audit of 2026-12-24. `let f = fn() { XS.clear() }`, `XS` a static, panicked in `Body::local`
(`dz_hir/src/lib.rs:535`, index out of bounds), in a function's body, a default, a constant and a base's arguments
alike.

What a closure kills and its type does not say is named by its local, a capture or a parameter. A static
is neither: it stands in for a local whose number is past every body's.

**Done** (2026-12-25): it is `DZ0568`, what a kill through a parameter the type does not allow is, and a type that says
`kills XS@items` allows it. In a default no type can allow it, since the default may kill no static either (D-0270): `DZ0442`, for a field's
default, a payload's, a parameter's, a constant and a constructor that needs no argument, and for a closure in a
closure there. A closure that only reads the static was right and is.

The other places that take the name of a local out of a place were read; each is asked of a capture, a parameter or a binding
only.

Tests: `tests/errors/closure_kills_a_static.dz`, which panicked, fourteen shapes that are refused and three that are not.

## Where the code is

| What | Where |
|---|---|
| what a closure kills | `crates/dz_flow/src/ties/report.rs`, the `closure` branch of `report` |
| which closures are in a default | `crates/dz_flow/src/lib.rs`, `check_body` |
