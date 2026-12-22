---
id: T-0808
title: Some temporaries are never dropped
milestone: M5
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-25](../audit-2026-12-22.md#aud-25): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0873 (TEST-02).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`

**Done** (2026-12-22): `Lower::unowned` answers whether an expression made a value nobody owns, and gives it to the statement to drop: `names_place` decides, on the Dazzle expression, since a temporary's C is a name like a place's. A receiver (`place`), a `switch`, `== none`, what `.clone()` copies and an argument given by value to a `&` parameter (`coerce_arg`: the right side of a comparison, for a `virtual` method and a C++ one too) all ask it. An optional an `if let &x` looks into goes the same way.

`compares_whole` keeps its own test, which is another question: whether reading both sides runs nothing. `made_fresh` is T-0809's.

The drop ledger went from 24 wrong to 8, which are T-0809's. The C of 4 of the 240 programs of `tests/run` changed besides the new test's, and all five are clean under AddressSanitizer and UBSan.

Found on the way: [T-0917](T-0917-clone-of-an-or-or-if-is-not-run.md).
