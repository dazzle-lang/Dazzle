---
id: T-0996
title: A call through a local or parameter ran the module's function of its name
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-24
---

GAME-15 of [the game's finds](../audit-game-2026-12-24.md). `act(10)`, where `act` is a parameter that holds
a function and the module has a function `act` too, called the module's, with only an "unused parameter"
warning. The same for a local, a field in a method, and a builtin's or a type's name.

**Why.** Everywhere else a bare name is looked up as a local first (`Checker::local`). A call's callee is
looked up on its own, to find overloads and constructors, and asked the module first.

**Fixed**: a callee of one name that is a local, a parameter or a field in scope, and holds a function, is
called as the value it is (spec §3.3, §7.1). One that holds anything else hides nothing, so
`let total = total(xs)` still calls the function. A path, `game::act(…)`, always names the module's.

Test: `tests/run/names_called`: a parameter, one with other arguments than the module's function, a `view fn`,
a field, a local in a method and in a block, a closure's parameter, one captured, and a generic function's.

## Where the code is

| What | Where |
|---|---|
| What a call's name is | `crates/dz_check/src/check/calls.rs`, `call` |
