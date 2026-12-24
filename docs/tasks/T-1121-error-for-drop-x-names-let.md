---
id: T-1121
title: The error for `drop(x)` names `let _ = x`
milestone: M22
status: open
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-35](../audit-game-2026-12-24.md#game-35), answered by the owner on 2026-12-24.

The owner does not want a function for it: `let _ = x` ends a value at once, and so does the end of a block. The help of `DZ0301` for `drop(x)` names the block and a function; it should give `let _ = x` first.
