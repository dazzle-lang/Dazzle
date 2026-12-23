---
id: T-0838
title: `drop` and `clone` through a bound end in "a gap in the compiler"
milestone: M6
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-45](../audit-2026-12-22.md#aud-45): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23. `is_special_trait` (`check/trait_calls.rs`) is asked of the trait a method was found in,
wherever that is: a bound, a trait object, and a type's own name. Only a value of a known type was asked
before. Test: `tests/errors/drop_called_through_a_trait.dz`, one of each.
