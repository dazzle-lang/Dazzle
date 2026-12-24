---
id: D-0230
title: `==` of arrays, and an integer type's limits
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-40](../audit-game-2026-12-24.md#game-40).

**`==` and `!=` compare two arrays of one length whose element type has `==`**, and an array of plain data is copied as any plain value is, a C struct's member included. **Every integer type has `MAX` and `MIN`**, `i32::MAX`, as constants of its own type.

**Left open by it, and refused for now** (2026-12-24, T-1125): whether an array is also `Eq` for a bound, `T: Eq`.
Two arrays compare with the operator; a generic function bounded by `Eq` does not take one, nor is one a
`HashMap`'s key. Saying yes would ask the same of `Hash` and `Ord`. A type parameter has no `T::MAX`, for the same
reason: it can be given later.
