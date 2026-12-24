---
id: D-0229
title: `mut` on one name of a tuple
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-11](../audit-game-2026-12-24.md#game-11).

**The names of a tuple take `mut` one by one**, `let (a, mut b) = f()`, beside `let mut (a, b)`, which marks them all.

**As built (T-1123).** At any depth, `let ((mut a, b), c)`, and in an `if let`, whose pattern is `let`'s. A `for` takes no `mut` at all, before one name or several, so `for a, mut b in xs` stays refused: its names cannot be changed today, and whether they may is a question of its own. `let mut (a, mut b)` is refused as said twice.
