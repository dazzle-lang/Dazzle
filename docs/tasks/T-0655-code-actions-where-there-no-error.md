---
id: T-0655
title: "Code actions where there is no error: add impl Drop, fill a complete switch"
milestone: M9
status: open
kind: feature
area: editor
---

The code actions half of T-0022, spec §17.4 item 6: actions offered at a cursor position or
a selection where the compiler reported nothing. A quick fix hangs off a diagnostic, and
those are built (every fix a diagnostic carries, T-0073 has the rest). What is left:

- **Add `impl Drop`** for a struct that owns something: a field `own ^T`, or one whose type
  has a `drop`. Where the struct has an `own` field and no `drop`, the compiler already
  says `DZ0412` (`crates/dz_check/src/check/decls.rs`, `check_owns_are_released`) but offers no
  fix: give it one, `certain: false`, that writes `impl Drop for Name { fn drop(&mut self)
  {} }` after the struct, with a body that releases each `own` field the way `std` does
  (read how `std`'s own `drop`s free an `own ^T` before choosing the call). Offer the same
  edit as an action on a struct's name when it has no `drop`, and none is needed.
- **Fill a `switch`'s arms** on one that covers every variant now, so it can be extended:
  as `DZ0513`'s quick fix does for a missing arm (`codes::NON_EXHAUSTIVE_SWITCH`), but
  writing an arm for each variant not written by name when the switch has a `default`.

Dropped from T-0022's list: **insert `move()`**. Since D-0106 a value that is not plain data
moves wherever it is used by value, and `move(…)` is no longer written (`DZ0423`).

Code actions are served from `crates/dz_lsp/src/lib.rs` (`Server::code_actions`, which
turns each diagnostic's fix into one); an action with no diagnostic needs a query in
`crates/dz_lsp/src/ide.rs` that takes an `Analysis` and an offset, tested in
`crates/dz_lsp/tests/ide.rs` without a client, as the other queries are.

| What | Where |
|---|---|
| DZ0412, raised with no fix | `crates/dz_check/src/check/decls.rs`: `check_owns_are_released` |
| DZ0513's fix, filling missing arms | `codes::NON_EXHAUSTIVE_SWITCH` where `crates/dz_check` raises it |
| Fixes turned into code actions | `crates/dz_lsp/src/lib.rs` |
| Editor queries and their tests | `crates/dz_lsp/src/ide.rs`, `crates/dz_lsp/tests/ide.rs` |
