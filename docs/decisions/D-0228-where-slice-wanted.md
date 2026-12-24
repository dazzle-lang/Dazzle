---
id: D-0228
title: `[]` where a slice is wanted
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-53](../audit-game-2026-12-24.md#game-53).

**`[]` is an empty slice where a slice is wanted**, `return []` from a function that gives a `&[]T` included. It borrows nothing, so it may leave the function.
