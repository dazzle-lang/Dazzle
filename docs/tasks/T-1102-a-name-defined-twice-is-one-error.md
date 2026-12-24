---
id: T-1102
title: A name defined twice: the type errors came first
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-24
---

GAME-42 of `docs/audit-game-2026-12-24.md`. Two functions `apart` with other parameters gave type errors in the
first one's body and at its calls, before DZ0302. It is DZ0302 alone now. The second one's signature no longer
replaces the first's, its body is not checked until it has a name of its own, and a call to the name is of an
unknown type.

A struct, enum, union or trait defined twice keeps the first one's members, so a use that means the second may
still add an error of its own.

Test: `tests/errors/function_defined_twice.dz`.

## Where the code is

| What | Where |
|---|---|
| The names defined twice | `collect_file` in `crates/dz_resolve/src/lib.rs`, `Resolution::redefined` |
| The second one passed over | `symbol_of` in `crates/dz_check/src/lib.rs` |
| A call to one | `call` in `crates/dz_check/src/check/calls.rs` |
