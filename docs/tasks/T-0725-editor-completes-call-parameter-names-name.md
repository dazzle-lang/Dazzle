---
id: T-0725
title: "The editor completes a call's parameter names, name: …"
milestone: M9
status: open
kind: feature
area: lsp
---

Any parameter may be passed by name, `name: value` (spec §7.2, D-0177, T-0068), and signature
help already follows an argument written so. Completion does not offer the names: inside
`rect(1, |)`, the parameters not yet given, `y:`, `w:`, `h:`, should be offered, each with
its type as the detail and a default's value where it has one, inserting `name: `. A name
already passed, by position or by name, is left out; so is everything for a function value,
a closure, and a C parameter its header leaves unnamed (`unnamed_in_c` in the checker), which
have no names. After a variadic parameter's arguments only the names after it fit.

Done when `ide::complete` at such a cursor lists exactly those names, held by a test in
`crates/dz_lsp/tests/ide.rs` beside `signature_help_follows_an_argument_passed_by_name`,
on `tests/run/named_arguments`.

## Where the code is

| What | Where |
|---|---|
| Completion | `crates/dz_lsp/src/ide.rs`, `complete`, `complete_scope` |
| Finding the call and its active argument | `crates/dz_lsp/src/ide.rs`, `signature_help` |
| Which parameters have no names | `crates/dz_check/src/check/places.rs`, `unnamed_in_c` |
