---
id: T-0713
title: A generated function with a result that only panics is noreturn, which msvc warns of (C4646)
milestone: M21
status: done
kind: bug
area: backend
---

A function whose body only panics is declared `DZ_NORETURN` in C (T-0240), whatever its
result, and msvc warns that a `noreturn` function has a non-void type (C4646), an error under
`/WX`. `dz bind`'s draft is full of them, a `#[review]` function's body being a panic, so
`a_binding_is_generated_from_a_header` failed on msvc once T-0708 let it get that far
(run 49679197953, on e5c715d9).

Done: a function with a C result is `DZ_NORETURN_VALUE`, which is `DZ_NORETURN` but on
msvc (and not clang-cl), where it is nothing. gcc, clang and TCC keep the attribute, which
is what made checked indices fast, and the one msvc leaves out is on a function that only
panics, so nothing on a hot path. `a_function_that_never_returns_is_noreturn` pins the
spelling.

## Where the code is

| What | Where |
|---|---|
| The two macros | `crates/dz_c/src/runtime.rs`, after `DZ_NORETURN` |
| Which one a function gets | `crates/dz_c/src/lower.rs`, the prototype after `never_returns(body)` |
| The test | `crates/dz/tests/run.rs`, `a_function_that_never_returns_is_noreturn` |
