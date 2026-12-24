---
id: T-1122
title: `[]` where a slice is wanted is an empty slice
milestone: M22
status: open
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-53](../audit-game-2026-12-24.md#game-53), answered by the owner on 2026-12-24.

Decided in D-0228: **`[]` is an empty slice where a slice is wanted**, `return []` from a function that gives a `&[]T` included. It borrows nothing, so it may leave the function.
