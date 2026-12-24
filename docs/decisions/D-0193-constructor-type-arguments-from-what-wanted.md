---
id: D-0193
title: A constructor's type arguments from what is wanted
status: decided
---

**Decided by the user, 2026-12-24: spec §8.1.** Raised by the audit of 2026-12-22,
[LANG-16](../audit-2026-12-22.md#lang-16). Built by T-1034.

**A constructor's type arguments come from the type wanted of it, wherever one is**: `static LIST:
List<Loud> = List()`, `let xs: List<i32> = List()`, `xs = List()`, a field's default, a struct
literal's field, a `return`, an argument. They had to be written again, `List<Loud>()`.

What the constructor's own arguments say comes first, so `let b: Box<Shape> = Box(Circle{})` still makes
a `Box<Circle>` and converts it. A literal has no type of its own, so it takes the one wanted:
`let b: Box<i64> = Box(5)`.
