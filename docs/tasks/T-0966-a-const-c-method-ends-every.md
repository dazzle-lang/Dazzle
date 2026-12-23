---
id: T-0966
title: A `const` C++ method ends every reference into its object
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B10: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A call of a `const` C++ method ends nothing: its receiver is a `&self`, and a C or
C++ call ends what is reachable through its `&mut` and `^mut` arguments alone (§6.7). The receiver
was taken for a `&mut` whatever the method said, so two results of `a.cref()` could not be held at
once.

## Where the code is

| What | Where |
|---|---|
| what a C or C++ call ends | `crates/dz_flow/src/ties.rs`, `call_effects`, `kills_unknown`; the same test in `ties/body.rs` |
| tests | `crates/dz_flow/tests/ties.rs`, `foreign_effects_only_kill_through_mutable_inputs_and_keep_unknowns_explicit`; `crates/dz/tests/run.rs`, `cpp_interop_hazards_are_refused`, cases `const_methods_end_nothing` and `const_then_not` |
