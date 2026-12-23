---
id: T-0865
title: Small refusals and messages
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-53](../audit-2026-12-22.md#aud-53): **low**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_resolve/src/lib.rs`, about line 1586

## Done (2026-12-23)

- **One error, not two**, for `static LIST: List<Loud> = List()`: T-0928.
- **`o = null`** on an optional says `none`, wherever it is written; `null` for any other type is named as
  `null`, not `^mut {unknown}` (`exprs.rs`, `coerce.rs`).
- **`t.0.1`**: a digit straight after a `.` is a tuple part to the lexer (`number`).
- **`sizeof(i32?)`**: `ExprKind::Type`, read by `parse_type_query_arg` where the argument is a type that no
  expression spells.
- **`DZ0436` on `List<&str>.pop() or return`**: a container that was given literals alone holds nothing that
  dies, which `Value::exact` says; anything untracked put in it takes that away (`not_exact`), and so does
  any way to the same place where it is not so (`merge_value`, which did not ask).
  `m.remove(&k)` is in what the map holds, and not in its key. `make(3).b.m.get(&3)` was fixed before.
- **`defer let`** is refused by the parser, as are a declaration and another `defer`.
- **"did you mean"**: the first by name of the nearest (`closest`).
- **`1 << 40`** on an `i32` is a warning, DZ0930, asked once the body has its types (`shifts_past_width`).

r348. Tests: `tests/run/nested_parts`, `tests/errors/null_for_optional.dz`, `shift_past_width.dz`,
`defer_declares.dz`, `popped_view_outlived.dz`.
