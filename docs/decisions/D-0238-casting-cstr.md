---
id: D-0238
title: Casting a `^cstr`
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-38](../audit-game-2026-12-24.md#game-38).

**`^cstr` casts to any other pointer type in `unsafe`**, as the others do between them. Some C libraries give text that the caller frees with a function that takes a `void*`, which could not be written.
