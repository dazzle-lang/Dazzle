---
id: D-0226
title: What is got from a guard ends with the guard
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-51](../audit-game-2026-12-24.md#game-51).

**Nothing got from a view struct that has a `drop` is used after that value ends.** Its `drop` is what gives back the right to what it views: a texture unlocked, a buffer unmapped. A use after it is an error, whether the reference was read from a field or returned by a method, and however the value ended: its scope, a move, `let _ = l`. A view struct without a `drop` stays as it is: what it views may outlive it.

Run on 2026-12-24: the audit's way round does not hold. With the slice in a private field, a method that says `in self`, or `tie @lent = m_pixels` and `in self@lent`, or slices it again, is accepted as well and writes after `unlocked`. So today no safe guard over a slice can be written.

**Chosen while building it (T-1119), each the stricter reading, open to be allowed later:**

- Moving the value into another local ends what it lent, though the guard lives on there.
- In a list, a tuple or an optional of them, any one ending ends what every one of them lent.
- A generic body takes a `view T`, a `view type` and a trait's value for one. A function given a `T` by value whose `in` says the result outlives it, `fn last<view T: Iterate>(it: T) -> T::Item in it@*`, stays valid (D-0093), and is given no view struct with a `drop` for that `T`: the call that gives one is the error, since the signature is what says so. Where the result holds the `T` too, the body is held to it instead.
