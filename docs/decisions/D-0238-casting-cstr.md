---
id: D-0238
title: Casting a `^cstr`
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-38](../audit-game-2026-12-24.md#game-38).

**`^cstr` casts to any other pointer type in `unsafe`**, as the others do between them. Some C libraries give text that the caller frees with a function that takes a `void*`, which could not be written.

**Built 2026-12-24** (T-1133). What was chosen where this is silent:

- **Either kind of pointer**, `^void` and `^mut void`: `unsafe` already takes a `^T` to a `^mut U`, and what
  is freed was the caller's.
- **Into `^cstr` as before**, from a `^u8` alone: any other pointer goes through `^u8`, which says
  that what it points at is bytes.
- **Not to a trait's object**, `text as ^Named`: that pointer carries the type it points at, and no type here
  implements the trait.
- **To `usize` and to a function through `^void`**, as `^cstr` is not a pointer the language does arithmetic on.
