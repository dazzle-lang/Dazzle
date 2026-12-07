---
id: D-0041
title: What a C `union` becomes
status: decided
revised: r222 (T-0380)
---

> **Revised, 2026-12-05, by the user (T-0380, r222):** reading a member nobody wrote is C's
> bargain only for a number, whose every bit pattern is a value. Reading a member whose type
> has bit patterns that are no value, a `bool`, an enum, any pointer, `^cstr`, a function, or
> a struct or array holding one, needs `unsafe`: the undefined-behaviour probes read a `bool`
> holding 2 and a pointer made of an integer, both from safe code. A number member, and a
> number inside a struct member, stays safe to read, and writing any member stays safe. What
> follows is the decision as first made.

**A type whose members overlap**, read and written as C does it — not a Dazzle `union`, which is tagged (§7.5) and would promise a discriminant the C type does not have, with an exhaustive `switch` that means nothing. So `RGFW_event` comes in with all its members, `e.type` reads the one C would, and reading a member nobody wrote is C's own bargain rather than something Dazzle can check. A literal may set **one** member, since they are the same bytes (`DZ0705`); the type is never defined by Dazzle, so its layout stays the header's (§15.2)
