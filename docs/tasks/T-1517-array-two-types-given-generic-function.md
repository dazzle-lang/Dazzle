---
id: T-1517
title: An array of two types given to a generic function is accepted
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

`take([1, "x"])`, with `fn take<T>(x: T)`, passed `dz check`, and the build failed with `DZ0801`. A generic call first asks each argument its type quietly, to find `T`; the array's was one with a wrong element, and the reading that counts was then
given that type to want, against which nothing is said. Elements are held to each other where the type wanted is itself wrong.

Found by an assertion only a debug `dz` had: a program told of no mistake holds nothing the checker could not make sense of. T-1514 and T-1515 were of this kind too. Every `dz` asks it now, and says `DZ0804` at the place, so `dz check` no
longer answers that all is well where the build cannot go on.

## Where the code is

| What | Where |
|---|---|
| `array_literal` | `crates/dz_check/src/check/aggregates.rs` |
| the question asked of every program | `first_error` in `crates/dz_hir/src/lib.rs`, asked in `crates/dz_driver/src/lib.rs` |
| the test | `tests/errors/array_of_two_types_in_a_generic_call.dz` |
