---
id: T-1133
title: A `^cstr` casts to another pointer in `unsafe`
milestone: M22
status: open
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-38](../audit-game-2026-12-24.md#game-38), answered by the owner on 2026-12-24.

Decided in D-0238: **`^cstr` casts to any other pointer type in `unsafe`**, as the others do between them. Some C libraries give text that the caller frees with a function that takes a `void*`, which could not be written.
