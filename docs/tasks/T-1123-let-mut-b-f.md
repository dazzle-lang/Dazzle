---
id: T-1123
title: `let (a, mut b) = f()`
milestone: M22
status: open
kind: feature
area: language
filed: 2026-12-24
---

From [GAME-11](../audit-game-2026-12-24.md#game-11), answered by the owner on 2026-12-24.

Decided in D-0229: **The names of a tuple take `mut` one by one**, `let (a, mut b) = f()`, beside `let mut (a, b)`, which marks them all.
