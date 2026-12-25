---
id: T-1246
title: A `virtual fn` with no body was warned that nothing reads its parameters
milestone: M22
status: done
kind: bug
area: diagnostics
filed: 2026-12-25
---

The tools audit of 2026-12-25 (WT-04). `pub virtual fn hear(&mut self, e: i32)` has no body to read `e` in, as a trait's method with none has not, and the
warning's fix renamed the parameter of a public interface.

## Where the code is

| What | Where |
|---|---|
| which bodies are asked | `crates/dz_flow/src/lib.rs`, `placeholder` |
| the warning and its help | `crates/dz_flow/src/unread.rs` |

**Done** (2026-12-25). It is not warned. An `override` and a method of an `impl` are, as before: a parameter that one does not read may be a mistake there as anywhere, and
`_e` says that it is not. Their help no longer says to remove it, which cannot be done.

Tests: `tests/errors/unread_parameters_of_methods.dz`.
