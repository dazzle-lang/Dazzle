---
id: T-1120
title: A function that takes a `T?` is given where one that takes a `T` is wanted
milestone: M22
status: done
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-33](../audit-game-2026-12-24.md#game-33), answered by the owner on 2026-12-24.

Decided in D-0227: **A function whose parameter is a `T?` is accepted where one whose parameter is a `T` is wanted**, when a `T` and a `T?` are stored the same way (a reference, a pointer, a function, a `Box`): it is only ever given a `T`, which it takes. **The other direction stays refused**: a function that takes a `T` may not stand where it can be given `none`. Where the two are stored differently (`i32` and `i32?`) it is refused as before, with a help that says to wrap it in a closure. Nothing was decided of results.

## Built

`given_less` reads the type of a function given where a function type is wanted: a parameter that is an optional of what the wanted type gives, stored the same way, counts as that. Every place that expects a type goes through it, so a field, an argument, a default, a static table and a callback's `(fn(…))?` take one alike, and a constructor's overloads and a generic call's type arguments are solved with it.

**The C needs no wrapper.** A `(&T)?` is a `typedef T const*`, so the two function types are one C type, and calling through either is defined, on the web too. What is not one C type is refused, and that is asked of the type, never guessed: `stored_as_its_optional` names fewer types than the C's own `niche`.

What may call a function value is worked out from its type (`rc_writes::fits`), so that pairs the two as well, or a call through a `fn(&T)` would not have counted what `show` writes.

## Where the code is

| What | Where |
|---|---|
| which function types fit, and the help | `given_less`, `stored_as_its_optional`, `optional_parameter_help` in `crates/dz_check/src/check/coerce.rs` |
| a generic call's arguments | `unify` in `crates/dz_check/src/check/generics.rs` |
| what a call through a value may run | `fits` in `crates/dz_flow/src/rc_writes.rs` |
| when C stores the two alike | `niche` in `crates/dz_c/src/types.rs` |
| the tests | `tests/run/optional_parameter_fits`, `tests/errors/optional_parameter_functions.dz` |
