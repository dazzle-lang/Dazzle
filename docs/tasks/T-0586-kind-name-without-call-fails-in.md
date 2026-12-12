---
id: T-0586
title: `Kind::name` without a call fails in the C backend
milestone: none
status: done
kind: feature
area: codegen
---

Spec §5.5 and §7.4 describe `Kind::name`. Written without a call, it is refused by the C
backend: `DZ0801`, "the type query `name`: the C backend does not build this yet".

## What was done (2026-12-12)

The checker typed `T::name` as a `&str`, and the C backend refused it. It is a string literal
of the type as its source writes it, `dz_check::type_name`, made where the query is lowered, so
in a generic it names the instance: `T::name` is `Pair<f32>`, `List<String>` or `i32?`.
`tests/run/type_name` prints an enum's, a struct's, a builtin's and a generic's, beside
`k.name()`, the variant's.

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | `type_query`: `TypeQuery::Name` |
| `crates/dz_check/src/lib.rs` | `type_name`: how a type is written |
| `tests/run/type_name/` | the program |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
