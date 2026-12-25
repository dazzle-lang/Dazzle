---
id: D-0250
title: A bare number among a generic call's arguments
status: decided
---

**The owner decided it, 2026-12-24**, on the audit of valid programs (VS-07).

**A bare number, integer or float, waits for the arguments that have a type before `T` is fixed.** `bigger(0, n)` with
`n: usize` is of `usize`, as `[0, n]` is (§5.3). Its default, `i32` or `f64`, is taken only where every argument for `T` is a
bare number. A number that does not fit what the others say is an error at the number.

No program that compiled before changes its meaning or its types (T-1212).

**As built** (T-1212, spec §8.1). The arguments given to `..T` say what `T` is as any other's (WT-03), and so do the
types a closure writes. Not decided here, and as it was: two bare numbers of which one is a float, `two(0, 1.5)`, is an
error, since the first alone says `i32`.
