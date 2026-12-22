---
id: D-0179
title: An assignment stores first, then drops the old value
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-02](../audit-2026-12-22.md#lang-02). Built by T-0797, which writes it into the spec and §21; until then the compiler does what it did.

`b = v` evaluated `v`, dropped the old `b`, then stored, so while a `drop` ran, `b` still named a
dying value that the `drop` could reach.

**An assignment stores the new value first and then drops the old one.** A `drop` that reaches the
place assigned to sees its new value.

- **Only where the difference can be seen**: where the old value's drop runs code a program wrote.
  A type whose drop only frees memory, `String` or `List<i32>`, may be dropped before the store as
  now, since nothing can look; `dz_flow`'s `Drops::only_frees` already tells the two apart. So most
  assignments pay nothing. The rest pay one move; measure it with `bench_ab.py`.
- **`Box` and `Rc` need their own fix as well** (T-0797): each takes its pointer out of the handle
  before it destroys the value, and an `Rc` keeps its count at one until the value's drop has ended.
