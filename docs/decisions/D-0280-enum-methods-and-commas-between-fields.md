---
id: D-0280
title: An enum's methods are in impl blocks, and fields may have commas between them
status: decided
revises: D-0139
---

**An enum has methods, in an `impl Dir { … }` block of its module, not in its own body** (the user's call, 2026-12-29), as a struct's may be (D-0139). Not chosen: in the body, after the variants, as a union's are. (§7.3, §7.4)

**A struct's fields may have commas between them** (the user's call, the same day): `struct Point { x: i32, y: i32 }`. An enum's and a union's variants could already, and a union's fields; "not only struct fields", so a field in an `#if`, a constant and an associated type may too. A method has none, nor a tie, whose commas are between its paths. `dz fmt` writes none.

A method may not have the name of what every enum has, `name()` and the rest: it would hide it, as a union's may not be `kind`.
