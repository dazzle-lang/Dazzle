---
id: T-0438
title: A constant array viewed as a slice had nowhere for the slice to point
milestone: M15
status: done
kind: bug
area: codegen
---

**Found by T-0436 on 2026-12-06**, writing the ECS query's `walked: &[]Entity = NO_ENTITIES`
with `const NO_ENTITIES: [0]Entity = []`. The checker accepted it and the C did not compile,
which is always a compiler bug (invariant 7). Two things were wrong:

- A constant is a C function computing its value. A constant array of literals was already
  one object in static storage, its function giving the address (`in_place_constant`), but
  an empty one, `[]`, was left out, so `&NONE[0..0]` took the address of a function's
  result. A `[0]T` is laid out with one element C needs and nothing reads, so the empty one
  is a static object now too, zeroed by C's `{ 0 }`, which no compiler warns at whatever
  the element (gcc's `-Wmissing-braces` did at `{ { 0 } }` for a struct's).
- A field's default is a function the struct literal calls, and it returned the default's
  own type: the array, where the field is a slice. The checker now gives such a default's
  body the field's type to return, so its function makes the slice, where the constant is
  still the static object. Made where the default is used, the slice would view a copy that
  is gone at the end of the statement. The flow check does not ask a default for a
  `return`, as it does not ask a constant.

`tests/run/const_array_slices` views an empty and a full constant array through a `let`, an
argument, a slicing and a field default, on gcc and clang.

## Where the code is

| Piece | Location |
|---|---|
| A constant array in static storage | `crates/dz_c/src/lower.rs`: `literal_tree`, `literal_text`, `in_place_constant`, `static_constant` |
| A default's return type | `crates/dz_check/src/check.rs` (the field default's `Body`), `crates/dz_check/src/build.rs` (`set_ret`); `crates/dz_c/src/lower.rs` (`function`, `ret`) |
| Not asking a default for a `return` | `crates/dz_flow/src/lib.rs` (`body`, `wants_value`) |
