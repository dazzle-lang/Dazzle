---
id: T-1088
title: A view given to a type's pack that is not `view` is accepted
milestone: none
status: done
kind: bug
area: generics
filed: 2026-12-24
---

Found while testing T-1085. `Many<&str>` of a `struct Many<..A>` was accepted, where any other
parameter has to be `view` to be given a view (`DZ0517`, spec §6.7). A struct that holds one is then
taken for a value that owns what it has: given to `spawn` in safe code, the thread printed the text
of another string, its own being freed. Each type of the pack is asked now.

Tests: `tests/errors/view_in_a_type_pack.dz`, and a case in `typed` and `typeerrors`.

## Where the code is

| What | Where |
|---|---|
| The check | `type_args` in `crates/dz_check/src/lower_type.rs`, by `check_view_arg` |
