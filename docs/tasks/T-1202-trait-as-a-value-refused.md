---
id: T-1202
title: A trait where a value is held passes the checker and fails in C
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-05). `Box<Shape>`, `Rc<Shape>`, `Weak<Shape>`,
`List<Shape>`, `[2]Shape`, `Shape?` and a parameter of type `Shape` were accepted, and the C had no type for them.

The owner decided it on 2026-12-14 (T-0644, point 1): "Refuse them for now". **Done** (2026-12-24), that part of
T-0644 alone; the `dyn` spelling is still open there.

- **`Box`, `Rc` and `Weak` of a trait** are `DZ0801`, not built yet. The help says to own one type, a `union` or a
  base with `virtual` methods, and to lend it as `&Shape`.
- **A trait anywhere else a value is held** is `DZ0545`, as an abstract struct is: an element, an optional, a
  tuple's part, a field, a parameter, a function type's, a type argument. The help says `&Shape` or `T: Shape`.
- `&Shape`, `^Shape`, `own ^mut Shape`, `(&Shape)?`, `List<&Shape>`, a bound, and `typeof<Shape>()` are as they were.

A type argument that was refused is not followed by a second error: a method of `Box<Shape>`, or its `?`.

## Where the code is

| What | Where |
|---|---|
| the refusal and where it looks | `crates/dz_check/src/lower_type.rs`, `refuse_trait_value`, `trait_by_value` |
| a path's head, which may be a trait | `crates/dz_check/src/check/trait_calls.rs`, `trait_fn_call` |
| `typeof` of a trait | `crates/dz_check/src/check/generics.rs`, `typeof_call` |
| no second error | `crates/dz_check/src/check/calls.rs`, `method_call`; `crates/dz_check/src/lib.rs`, `refuse_optional_nullables` |

Tests: `tests/errors/trait_as_a_value`; `tests/run/trait_lent`.
