---
id: T-1030
title: A function value is called through a reference
milestone: M12
status: done
kind: feature
area: checker
filed: 2026-12-24
---

D-0182: `handlers[0](x)` on a `List<fn(i32)>`, `for &f in handlers { f(x) }` and
`if let &f = m.get(&k) { f(x) }`.

## Where the code is

| What | Where |
|---|---|
| the function read out of the reference | `crates/dz_check/src/check/calls.rs`, the end of `call` |
| `&double`, a reference to a function named as a value | `crates/dz_c/src/lower.rs`, `ExprKind::Ref` |

**Done** (2026-12-24). The callee is read out of the reference, so what checks a call of a function
value checks this one. A `&T?` of functions is still refused, with the help its `T?` has.

Found on the way: `through(&double)`, where a `&fn(i32) -> i32` is wanted, gave the C the function's
own address where it wanted the address of a value that holds it. gcc refused the program, and with
the others it crashed as soon as the reference was called, which nothing could do before. The function
is now put in a local first, as any other value with no place is.

Tests: `tests/run/fn_through_reference` on tcc, clang, gcc and cl, `call_through_references` in
`tests/workspace/typed/`, `calls_a_reference_to_a_number` in `typeerrors/`.
