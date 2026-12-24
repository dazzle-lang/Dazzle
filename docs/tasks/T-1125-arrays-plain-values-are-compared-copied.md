---
id: T-1125
title: Arrays of plain values are compared and copied, and an integer names its limits
milestone: M22
status: open
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-40](../audit-game-2026-12-24.md#game-40), answered by the owner on 2026-12-24.

Decided in D-0230: **`==` and `!=` compare two arrays of one length whose element type has `==`**, and an array of plain data is copied as any plain value is, a C struct's member included. **Every integer type has `MAX` and `MIN`**, `i32::MAX`, as constants of its own type.
