---
id: T-1127
title: A `Box<T>` is `Clone` where `T` is and has no `virtual` method
milestone: M22
status: open
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-05](../audit-game-2026-12-24.md#game-05), answered by the owner on 2026-12-24.

Decided in D-0232: **A `Box<T>` is `Clone` where `T` is `Clone` and has no `virtual` method**: a new box with a copy. With a `virtual` method the box may hold a type derived from `T`, and a copy made as a `T` would cut it, so it stays refused, and the error says why. Rust draws the line in the same place, at `Box<dyn Trait>`.
