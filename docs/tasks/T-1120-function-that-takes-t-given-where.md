---
id: T-1120
title: A function that takes a `T?` is given where one that takes a `T` is wanted
milestone: M22
status: open
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-33](../audit-game-2026-12-24.md#game-33), answered by the owner on 2026-12-24.

Decided in D-0227: **A function whose parameter is a `T?` is accepted where one whose parameter is a `T` is wanted**, when a `T` and a `T?` are stored the same way (a reference, a pointer, a function, a `Box`): it is only ever given a `T`, which it takes. **The other direction stays refused**: a function that takes a `T` may not stand where it can be given `none`. Where the two are stored differently (`i32` and `i32?`) it is refused as before, with a help that says to wrap it in a closure. Nothing was decided of results.
