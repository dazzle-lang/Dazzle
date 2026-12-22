---
id: T-0283
title: A user function named as a runtime helper, first_of, loses to the helper in C++: ADL on a dz::rt argument
milestone: M12
status: done
kind: feature
area: codegen
---

A module-private function is called unqualified in C++. Given an argument of a runtime type,
such as the array a variadic parameter takes, argument-dependent lookup also finds
`dz::rt`'s helpers, and one of the same name wins: a user's `fn first_of(found: ..Thing?)`
compiled to a call of `dz::rt::first_of`, and the C++ was rejected (DZ0803). Found writing
`examples/ecs`, which calls its helper `entity_of`. The fix is to qualify such calls, or to
give the runtime's helpers names no Dazzle identifier can have.

## Where the code is

| Piece | Location |
|---|---|
| The helpers | `crates/dz_cpp/src/runtime.rs` (`first_of` and its neighbours) |
| Call emission | `crates/dz_cpp/src/lib.rs` |

**Done (2026-12-05), with the C++ output (T-0342).** C has no argument-dependent lookup, and
the C output names every function with its module (`former_cpp_errors__first_of`) and every
runtime helper `dz_…`, which no Dazzle identifier is written as. `tests/run/former_cpp_errors`
calls a `first_of` of its own.

**Corrected (2026-12-22, T-0790).** "Which no Dazzle identifier is written as" was not so: a module
`dz_rt`, or two names such as `size_of` and a type's `size_of__i32`, could still meet in the C.
`crates/dz_c/src/names.rs` now keeps them apart.
