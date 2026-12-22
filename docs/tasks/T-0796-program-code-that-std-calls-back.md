---
id: T-0796
title: Program code that `std` calls back is not counted either
milestone: M5
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-13](../audit-2026-12-22.md#aud-13): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0795 (AUD-12).

**Done** (2026-12-22): r324, with T-0795, which needed the same function. `std_ops` in `crates/dz_flow/src/rc_writes.rs` works out what each of `std`'s functions runs on its type parameters, a `drop` and trait methods by name, itself or through another of `std`'s; a call into `std` adds what those write for the types it is given. A trait's method called on a type of the program's counts that type's own `impl` alone, where every `impl` of the name was counted before.

`tests/errors/std_calls_back_and_writes.dz` has a function for each container method that drops, compares, hashes, clones or prints; each was run under AddressSanitizer and read freed memory.
