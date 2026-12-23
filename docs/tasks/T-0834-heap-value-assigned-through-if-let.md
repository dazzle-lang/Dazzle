---
id: T-0834
title: A heap value assigned through an `if let` alias can leak
milestone: M22
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-35](../audit-2026-12-22.md#aud-35): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/release.rs`

Done 2026-12-23. The `&mut` binding of an `if let` or a `switch` is the value, or a part of it, by another name,
and `crates/dz_flow/src/release.rs` never looked at what was written through one. `aliases` lists them, and
each question about a replacement follows them as it follows a `&mut` parameter: a local's (`replacing`), a
parameter's (`use_keeps`), a type's own methods (`replaces_self`, `replaces_self_by_ref`), a container's
methods (`adds_foreign`) and its elements (`lent_to_keep`). Besides the audit's program, four more leaked: a
union followed through a local, one changed by its struct's method or by a function given `&mut` of it, and an
optional's payload lent on to a function.

Test: `renamed` in `tests/run/region_skipped_drops`, five leaks without the change.
Measured with `tools/bench_ab.py` on Windows: the C of all 16 bench programs is the same before and after.
