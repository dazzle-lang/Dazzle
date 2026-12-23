---
id: T-0841
title: `str::from_utf8(&xs)` on an array fails in the C compiler
milestone: M12
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-48](../audit-2026-12-22.md#aud-48): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23. The lowering of `str::from_utf8` (`crates/dz_c/src/lower.rs`) read its argument as a slice
whatever it was; it goes through `coerce_arg` now, as the argument of any call does. Test: `tests/run/utf8`,
with an array and an array literal.
