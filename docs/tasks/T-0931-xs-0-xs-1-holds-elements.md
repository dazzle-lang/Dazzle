---
id: T-0931
title: `(xs[0], xs[1])` holds the elements, not references to them
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-23
---

`let t = (xs[0], xs[1])` on a `List<i32>` held two references, so the usual swap silently gave `2 2`
for `1 2`. The rule is D-0178's.

| What | Where |
|---|---|
| a part read as its value | `part_value`, `crates/dz_check/src/check/for_loop.rs`, over `read_element` |
| tuples, arrays, `(..t, x)` | `exprs.rs` (`ExprKind::Tuple`), `aggregates.rs` (`array_literal`), `packs.rs` (`tuple_with_spread`) |
| an argument that decides a type parameter | `solve_call`, `generics.rs` |

## Done (2026-12-23)

r354. `part_value` writes the read of the element into the tree, so ownership, ties and the C see a
value. No program of `std`, the examples or the tests was refused by it.

Tests: `tests/run/element_values`, `tests/errors/element_in_a_tuple.dz`.
