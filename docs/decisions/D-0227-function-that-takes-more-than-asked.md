---
id: D-0227
title: A function that takes more than is asked may stand in for one that takes less
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-33](../audit-game-2026-12-24.md#game-33).

**A function whose parameter is a `T?` is accepted where one whose parameter is a `T` is wanted**, when a `T` and a `T?` are stored the same way (a reference, a pointer, a function, a `Box`): it is only ever given a `T`, which it takes. **The other direction stays refused**: a function that takes a `T` may not stand where it can be given `none`. Where the two are stored differently (`i32` and `i32?`) it is refused as before, with a help that says to wrap it in a closure. Nothing was decided of results.

**As built (T-1120).** The two that are stored the same are a `&T` and a `&mut T`, a function and a `&cstr`. A pointer and a `Box` have no optional (`DZ0907`): each says already that it may hold nothing, so there is no such function to ask of. A `&Trait`, a `&str`, a slice and a `&T` of a type parameter are two words where the optional is a struct, or may be, so they are refused with the numbers.
