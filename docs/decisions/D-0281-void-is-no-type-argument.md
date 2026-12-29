---
id: D-0281
title: void is no type argument
status: decided
---

**`void` may not stand for a type parameter**, written or worked out (the user's call, 2026-12-29). A generic's body holds, takes and returns values of `T`, and is checked once for every `T`; `void` has none, so what was accepted here failed in the C compiler or worked by luck. (§8.1)

Not chosen: making `void` a type with one value, as Rust's `()` is, so that `fn retry<T>(f: fn() -> T) -> T` covers a function that returns nothing. It may still be done, and would refuse nothing that is right today. Until then such a function has another beside it, which takes a `fn()`.
