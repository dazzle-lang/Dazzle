---
id: T-1243
title: A name that is not found was answered with a name of another kind, and once for each use
milestone: M22
status: done
kind: bug
area: diagnostics
filed: 2026-12-25
---

The tools audit of 2026-12-25 (WT-22, WT-28, WT-41).

## Where the code is

| What | Where |
|---|---|
| a name that is assigned and not found | `crates/dz_resolve/src/walk.rs`: `unresolved`, `declaration_of`, `variables` |
| a macro that is not found | `crates/dz_macro/src/lib.rs`: `lookup` |
| a private dependency's types in public signatures, DZ0311 | `crates/dz_resolve/src/walk.rs`: `check_exported`, `report_leaks` |
| a tuple that is assigned | `crates/dz_check/src/check/places.rs` |

**Done** (2026-12-25).

- **`line = String("a")` with no `let`** said "did you mean `Clone`?", once for each later use of `line` too. Only a variable is near to a name that is
  assigned: a local, a field or a static. Where none is, the help is `let line = …`. A later use of the name in the same function says nothing more.
  `(from, to) = pair()` is one error, for the first name, and says `let (from, to) = …`; where the names do exist it says that a tuple of variables is not
  assigned to, which it is not.
- **`twice!(4)`, a macro of an opened dependency,** had no help. It is `lib::twice!`, or `#lib::make` for one that writes declarations. A macro that is not
  `pub` is not offered.
- **`DZ0311`** was said for each place a private dependency's type is in, seven for one missing word. It is one error for each dependency of a module, at the
  first place, and its help lists every type: `export = ["World", "Club"]`.

A misspelt name that is only read is still an error at each use, since each is a place to correct.

Tests: `tests/errors/assigned_with_no_let.dz`; `crates/dz_driver/tests/opened.rs`: `a_macro_of_an_opened_dependency_is_named_with_it`, `the_help_writes_the_fix`
and `each_mistake_is_one_error_where_it_is_made` (`tests/workspace/opened_errors/libs/leaky`).
