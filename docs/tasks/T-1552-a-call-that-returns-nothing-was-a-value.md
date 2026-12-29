---
id: T-1552
title: A call that returns nothing was accepted as a value
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-29
---

`(1, nothing())`, `[nothing()]`, `take(nothing())`, `Box(nothing())`, `&nothing()` and `nothing() == nothing()`, for a `fn nothing()` that returns nothing, passed `dz check`, and the C compiler refused the program: "field has
incomplete type `void`". Only a `let` of one was refused. So was `void` accepted as the type of a field, a parameter, a part of a tuple, an array's element and an optional's value. `tools/fuzz_mutate.py` found the first, seed 260453.

Each is DZ0501 now, at the call or at the type. `^void`, a function's `-> void` and a `fn() -> void` are as they were.

The other way about, `x == return` was accepted, as `x + return` is, and could not be built (DZ0801, seed 261468). It builds: the program has left before anything is compared.

## Left

A type parameter may still be `void`: `run(nothing)` for a `fn run<T>(f: fn() -> T) -> T` works, and `List<void>()` with nothing put in it, while a `fn keep<T>(f: fn() -> T)` with `let x = f()` in it is refused by the C compiler. Whether
`void` may be a type argument is the language's to say, and is with the owner's questions.

## Where the code is

| What | Where |
|---|---|
| The values | `nothing_as_a_value` in `crates/dz_check/src/build.rs`, said by `report_nothing_as_a_value` in `src/check/literals.rs` |
| The written types | `holds_a_value` in `crates/dz_check/src/lower_type.rs`, said by `refuse_written_types` in `src/lib.rs` |
| The comparison | `binary` in `crates/dz_c/src/lower/operators.rs` |
| The tests | `tests/errors/nothing_as_a_value.dz`, `compared` in `tests/run/never_where_a_value_is_wanted` |
