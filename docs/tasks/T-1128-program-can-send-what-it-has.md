---
id: T-1128
title: A program can send what it has printed at once
milestone: M22
status: open
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-34](../audit-game-2026-12-24.md#game-34), answered by the owner on 2026-12-24.

Decided in D-0233: **`std` has a function that sends out what `print!` and `println!` hold**, which `dz api` finds. `println!` itself stays as it is: into a pipe it is held until the buffer fills or the program ends, since a write at each line would cost every program that prints much. Whether to write by line is not to be measured now.
