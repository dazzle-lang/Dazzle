---
id: D-0231
title: `from_value` takes any integer type
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-19](../audit-game-2026-12-24.md#game-19).

**`E::from_value(n)` takes a value of any integer type**, so a `u8` read from a file needs no cast. One that is out of the enum's range is `none`, as one that names no value is. Changes D-0130, whose `i64` generic code relies on: `fn parse<E: Enum>(n: i64)` goes on working.
