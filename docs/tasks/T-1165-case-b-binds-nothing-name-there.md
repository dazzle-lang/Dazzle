---
id: T-1165
title: case A(_), B(_) binds nothing, and a name there is refused
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-24
---

`union V { A { x: i32 }, B { y: i64 } }` and `switch v { case A(_), B(_) { … } }`: clang and gcc refuse the C, which
makes a local of `B`'s type from `A`'s payload. Found by the threads audit (CT-21).

Looking for the same beside it found worse. The arm kept the last pattern's binding and the first one's variant, so
`case Small(_), Text(&t)` on a `Small` gave `t` as a `Text` made of its bytes, an `i32` read as a `String`'s pointer: a
pointer of the wrong type is only a warning in C. `case Nothing, Dot(d)` read a payload nobody wrote.

## Where the code is

| What | Where |
|---|---|
| an arm's patterns and its binding | `switch` in `crates/dz_check/src/check/patterns.rs` |
| the same over a C union with a tag | `tagged_switch` in `crates/dz_check/src/check/tagged.rs` |
| the names an arm brings into scope | `ExprKind::Switch` in `crates/dz_resolve/src/walk.rs` |
| the payload's local in C | `crates/dz_c/src/lower/switch.rs`, which makes one only for a binding |

**Done** (2026-12-24). A `_` gives the arm no binding, so nothing after the checker reads a payload for it. A name in an
arm for several variants is `DZ0547`, once an arm, also where the payloads have the same fields: they are two types. The
resolver no longer says beside it that the name is bound twice.

Two found while looking, fixed here: a binding of an enum's variant, `case On(x)`, reached the C backend, which said
"the type Error" (`DZ0801`), and `case key(_), motion(_)` over a C union with a tag said that `_` was bound.

Tried, forty programs, each run or refused as it should be:

- `case A(_)` alone, with a payload that has a `drop` (dropped once, after) and one that only moves (whole after);
  `&_` and `&mut _`; `_` beside an empty variant and beside a bare name; carried structs; a generic union in a generic
  function; a `switch` that gives a value; one on a temporary; one nested in another; the union assigned inside the arm.
- `if let _ = v` and `let _ = t` take the value and drop it there, `if let &_ = v` leaves it; `let (_, x) = t` takes
  all of `t`, as `let (a, x) = t` does; a `_` parameter owns its argument, dropped when the function ends; `for _ in
  xs`. These were right and are as they were. `if let A(_) = v` is not Dazzle.
- `&mut _` of a union that cannot be written is still `DZ0507`, and `_` is not a name to read.

Tests: `tests/run/case_binds_nothing`, `tests/run/c_tagged_union`, `tests/errors/case_name_for_several_variants`.
