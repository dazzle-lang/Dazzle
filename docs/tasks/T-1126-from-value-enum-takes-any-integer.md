---
id: T-1126
title: `from_value` of an enum takes any integer
milestone: M22
status: open
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-19](../audit-game-2026-12-24.md#game-19), answered by the owner on 2026-12-24.

Decided in D-0231: **`E::from_value(n)` takes a value of any integer type**, so a `u8` read from a file needs no cast. One that is out of the enum's range is `none`, as one that names no value is. Changes D-0130, whose `i64` generic code relies on: `fn parse<E: Enum>(n: i64)` goes on working.
