---
id: T-1150
title: A struct that keeps an array of raw pointers could not be made
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

`struct Pair { pub two: [2]^mut c::Obj }` with a `drop`, or beside a `List`, was `DZ0436` at every `let` of one: "aggregate view bindings are not modeled
yet". A raw pointer in a field says nothing of what it points at, and has not been taken for a view there; an array of them was,
so a value of the struct held a view nobody could say the place of. Found writing the tests of T-1145.

## Built

An array of raw pointers in a field, however deep, is no more a view than one pointer is. One a `view struct` names in a tie is as before.

## Where the code is

| What | Where |
|---|---|
| the rule | `holds`, `only_pointers` in `crates/dz_check/src/ties.rs` |
| the tests | `tests/c_soundness/c/arrays_of_*.dz` |
