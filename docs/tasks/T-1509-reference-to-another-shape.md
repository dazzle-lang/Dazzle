---
id: T-1509
title: A reference to a value is taken as one to another type
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

`let a: &i32? = &x` was accepted, and `a or 0` read the flag from whatever memory followed `x`: it printed 4754128 where `x` was 7. No `unsafe`
was written. Found by `tools/fuzz_mutate.py` (seed 282417), as a slice that the C compiler refused, and then by trying each kind of reference
beside each kind of conversion:

| What was given | Where | Before |
|---|---|---|
| `&i32` | `&i32?`, `^i32?` | wrong memory read |
| `&[2]i32` | `&[2]i32?` | wrong elements |
| `&(i32, i32)` | `&(i32?, i32)` | wrong parts |
| `&fn() -> i32` | `&view fn() -> i32` | read past the function |
| a closure giving `i32` | `view fn() -> i32?` | gave 0 where it was 3 |
| `[2]i32`, `&[2]i32` | `&[]i32?` | wrong elements |
| `&[]i32` | `&[]i32?` | the C did not compile |
| `&[]&mut i32`, `&[]&i32` | `&[]&i32`, `&[]^i32` | the C did not compile |
| `fn() -> i32` | `fn() -> i32?` | the C did not compile |

`assignable` says what a value may be made into, and it asked itself again of what a reference refers to. That is asked of `reads_as` now, and of
`is_a` for an element of a slice and what a function gives: the same type, or one that promises less and is the same in memory. An array behind a reference is still made a slice, `&&[]i32` from `&xs`: that one was made as it should be. The message says
to make the value first. In 0.6 and every release before it.

## Where the code is

| What | Where |
|---|---|
| the rule | `crates/dz_hir/src/ty.rs`: `assignable`, `reads_as`, `is_a` |
| the message | `crates/dz_check/src/check/coerce.rs`: `mismatch`, `referred` |
| the test | `tests/errors/reference_read_as_another_shape.dz` |
