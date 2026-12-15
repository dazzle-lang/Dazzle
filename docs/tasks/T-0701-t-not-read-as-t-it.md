---
id: T-0701
title: "A &T? is not read as the T? it refers to where a T? is wanted: the checker tries to wrap it in an optional"
milestone: none
status: done
kind: bug
area: checker
---

Valid code refused, found writing the raylib binding's trace log callback (2026-12-15).
§5.2: a `&T` is accepted where a `T` is wanted and copies the plain data it refers to, and a
`&T?` dereferences to a `T?`. `fn f(r: &i32?) -> i32? { return r }` was refused, "expected
`i32`, found `&i32?`", and so was a `&(fn(i32))?` read as its optional, a `MutexGuard`'s
`get()` of one: where a `T?` is wanted the read looked for the `T` alone, as `return m` into
a `Movie?` reads a `Movie`, and never for the optional itself.

## Done

The read through a reference tries the wanted type whole as well as its value. One that is
not plain data is still refused, `DZ0402`, as any move out of a borrow. `typed/` reads an
`&i32?` and a `&(fn(i32) -> i32)?` as their optionals, and `tests/flow/
read_move_only_through_reference.dz` refuses a `&String?` read as a `String?`.

## Where the code is

| What | Where |
|---|---|
| The read through a reference | `crates/dz_check/src/check.rs`, where `checked` is coerced to `expected`: `Ty::Ref { inner, .. } = &got` |
| The tests | `tests/workspace/typed/src/typed.dz`, `optional_through_reference`; `tests/flow/read_move_only_through_reference.dz` |
