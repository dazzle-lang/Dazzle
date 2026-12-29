---
id: T-1573
title: void could stand for a type parameter, and the C compiler refused it
milestone: M12
status: done
kind: bug
area: generics
filed: 2026-12-29
---

Found with T-1552, and put to the owner, who chose that it is refused (D-0281). `let b: Slot<void>` reached the C compiler as `void v;`.

Said in `check_bounds`, where every type argument passes, written or worked out, of a call, a type, a trait and an associated type; the places that skipped a parameter with no bounds look for a `void` first. Nothing in `std`, the examples or the tests used one.

`tests/errors/void_for_a_type_argument.dz`.

## Where the code is

| What | Where |
|---|---|
| The refusal | `check_bounds`, `gives_nothing`, `crates/dz_check/src/bounds.rs` |
| `void` held by a field, a tuple or an array | `holds_a_value`, `crates/dz_check/src/lower_type.rs` |
