---
id: T-0807
title: Assigning a whole base through `&mut Base` overwrites the derived struct's fields
milestone: M4
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-24](../audit-2026-12-22.md#aud-24): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**Needs the user's decision first**: D-0191.

**Done** (2026-12-22, r334): a base stored through a reference, a pointer, `std::replace` or `std::take` goes through `dz_store__T`, which writes its fields and neither its padding nor its method table (`base_store_fn`, `crates/dz_c/src/glue.rs`); what those fields held is taken out first and dropped as a base alone. Only a struct that another inherits is stored that way, so every other assignment's C is as it was: of the run programs' only `relocate`'s changed, by one table.

**It was worse than the audit found.** A base with `virtual` methods *read* through a `&Base` kept the derived type's table: a copy, a `.clone()`, `return self`, a `^Base` read or a `take`. Its next virtual call ran the derived method on a base's bytes: AddressSanitizer reports a stack overflow in safe code, and 0.5 has it too. `return self` also emptied the original. A copy made there is a base now (`own_table`; `copies_a_base` in `crates/dz_check/src/moves.rs`). `tests/run/base_assigned` has every shape, checked under AddressSanitizer with gcc's and clang's output the same.
