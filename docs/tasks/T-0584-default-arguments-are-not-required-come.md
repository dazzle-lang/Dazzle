---
id: T-0584
title: Default arguments are not required to come last
milestone: none
status: done
kind: bug
area: checker
---

Spec §7.2 says parameters with defaults come after those without. `fn early(a: i32 = 1, b: i32)`
is accepted, and runs.

## What was done (2026-12-12)

A positional parameter with no default after one with a default is `DZ0921`, a new code, one
error for each such parameter, naming the first that has a default and the fix: give it a
default too, or move it before that one. Functions, methods, constructors, trait methods and
generics are checked where their parameters are lowered, once each. The parameters after a
variadic one are passed by name (D-0072), so they may have defaults in any order and are not
held to it. Nothing in `std`, the examples or the corpus broke the rule. `dz explain DZ0921`
has a wrong and a right program.

| Where | |
|---|---|
| `crates/dz_check/src/lib.rs` | `param_sigs`: the check, before the variadic one |
| `crates/dz_diag/src/codes.rs` | `DEFAULT_NOT_TRAILING` |
| `tests/errors/default_not_trailing.dz` | every kind of declaration, and by-name parameters |
| `tests/workspace/typeerrors/src/errors.dz` | `default_not_trailing`; `typed`'s `weighted` is the by-name case |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
