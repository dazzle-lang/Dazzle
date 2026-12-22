---
id: T-0785
title: A field moved out of a temporary is dropped twice
milestone: M5
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-02](../audit-2026-12-22.md#aud-02): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0873 (TEST-02).

**What was done (2026-12-22).** The checker writes a `Move` around a by-value read of a part of a
value nothing holds, as it does for a part of a local (`Body::part_of_temporary` in `dz_hir`,
`dz_check::moves`). The C takes the part and drops the rest as the statement ends
(`take_part` in `lower.rs`), so no `drop` runs on what was moved out, a program's own included. A
type whose drop is only ever run whole, a polymorphic one, has the part reset first. A tuple's
other parts are dropped as a struct's fields are.

**Found on the way, the same cause, and worse.** The walk that writes the moves, and the one that
checks them, stopped at a field without looking at the call it is read from. In
`let n = wrap(s).b`, `s` was given to `wrap` and dropped there, but was never marked moved: using
it afterwards was accepted and read freed memory (AddressSanitizer: heap-use-after-free). Both
walk into it now, so that is `DZ0401`.

A part of a value whose type has a `drop` was taken too, which §6.4 refuses of a local. It is
`DZ0440` here as well.

Tests: `tests/run/temporary_parts`, `tests/flow/part_of_a_temporary.dz`. `tools/drop_ledger.dz` no
longer drops anything twice; the 24 it still says are wrong are T-0808 and T-0809.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 5604
