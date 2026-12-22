---
id: T-0795
title: What a `drop` frees through a handle is not counted where values are dropped
milestone: M5
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-12](../audit-2026-12-22.md#aud-12): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tools/fuzz_ties.py`

**Done** (2026-12-22, r324): r324. `crates/dz_flow/src/drop_points.rs` finds every place a body drops a value: after an expression, at an assignment, and each local whose scope ends with it still there. `rc_writes.rs` counts those for what a function writes, and `ties/body.rs` (`dropped`, `local_dropped`, `guards_dropped`) ends the views at each, with the code that does it for a call (`values_written`).

`tests/errors/drop_writes_through_a_weak.dz` has one function per drop point, and `tests/run/rc_drops_beside_a_view` what stays accepted. Each refused function was let through (`DZ_FUZZ_ALLOW`) and run under AddressSanitizer: every one read freed memory. `tools/fuzz_ties.py` has values with such a `drop` and `eq`; 200 cases found nothing.

What cannot be told is taken to drop: a list emptied by `append` and then dropped is refused, as is a value moved out on one path only, and a generic function that drops its `T` counts as dropping any type of the program's.

## Where the code is now

| what | where |
|---|---|
| the drop points of a body | `crates/dz_flow/src/drop_points.rs` |
| what each function, `drop` and `std` callback writes | `crates/dz_flow/src/rc_writes.rs`: `callee`, `on_type`, `dropped`, `std_ops` |
| views ended there | `crates/dz_flow/src/ties/body.rs`: `dropped`, `writes_end`, `values_written` |
