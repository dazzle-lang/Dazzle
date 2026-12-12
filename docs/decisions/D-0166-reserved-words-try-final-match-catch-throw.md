---
id: D-0166
title: try, final, match, catch and throw are reserved, beside collect
status: decided
---

**Decided by the user, 2026-12-12 (T-0585), r260: spec §2.7.**

**The question.** §2.7 and §9.9 listed `collect` as reserved, for the fourth error clause
D-0018 keeps open, and the compiler took it as a name. T-0585 asked whether to reserve it or
take it out of the spec, and whether other words were worth keeping while no program uses
them.

**The resolution.**

- **`collect` is reserved**, as the spec said: `let collect = 1` is `DZ0206`.
- **So are `try` and `final`**, for what they may yet be: a `try { … }` block over a chain of
  `or` clauses, and a method that a `virtual` method's overriders may not override again.
  Rust reserved `try` before it used it, which is the point: a word taken later breaks every
  program that named something with it.
- **So are `match`, `catch` and `throw`** (the user's addition), words other languages spend
  on what Dazzle writes otherwise: `match` is `switch` (§10.3), and Dazzle has no exceptions
  (§9). Reserved, they are answered with what Dazzle writes instead, never read as a name.
  `match x {` and `try { … } catch` already had a hint of their own (T-0059).

`select` was left out: game code names a selection with it, and nothing plans a use for it.
The cost of each word is that a program cannot name anything with it; `match` is the one most
likely missed, a sports game's match.

Spec: §2.7.
