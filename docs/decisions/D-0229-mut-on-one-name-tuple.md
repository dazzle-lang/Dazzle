---
id: D-0229
title: `mut` on one name of a tuple
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-11](../audit-game-2026-12-24.md#game-11).

**The names of a tuple take `mut` one by one**, `let (a, mut b) = f()`, beside `let mut (a, b)`, which marks them all.
