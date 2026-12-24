---
id: D-0233
title: Printed text is held in a pipe, and `flush` sends it
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-34](../audit-game-2026-12-24.md#game-34).

**`std` has a function that sends out what `print!` and `println!` hold**, which `dz api` finds. `println!` itself stays as it is: into a pipe it is held until the buffer fills or the program ends, since a write at each line would cost every program that prints much. Whether to write by line is not to be measured now.
