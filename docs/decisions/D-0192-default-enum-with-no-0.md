---
id: D-0192
title: The default of an enum with no 0
status: decided
---

**Decided by the user, 2026-12-23: spec §6.2, §7.4.** Raised by the audit of 2026-12-22,
[LANG-15](../audit-2026-12-22.md#lang-15); built by T-0934.

`enum E { A = 5  B = 6 }`, then `let e: E` held 0, and a `switch` panicked: "`0` is none of `E`'s
variants".

**An enum with no variant that is 0 has no default**, so a binding, a field, an array or a union's
payload of one is given a value, or is optional (`DZ0590`, `DZ0512`), as for a function value
(D-0180).

- A `#[flags]` enum keeps its default: 0 is no flag, a value it has.
- So does an enum a C header declares: C zeroes one, and it may hold any number.

**Not chosen.** Taking the first variant: a default would then not be all zeros, so every array and
struct holding one would have to be built, and which variant is first would come to matter.
