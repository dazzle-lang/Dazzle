---
id: T-1119
title: What a guard lends is used after the guard has dropped
milestone: M22
status: open
kind: bug
area: checker
filed: 2026-12-24
---

From [GAME-51](../audit-game-2026-12-24.md#game-51), answered by the owner on 2026-12-24.

Decided in D-0226: **Nothing got from a view struct that has a `drop` is used after that value ends.** Its `drop` is what gives back the right to what it views: a texture unlocked, a buffer unmapped. A use after it is an error, whether the reference was read from a field or returned by a method, and however the value ended: its scope, a move, `let _ = l`. A view struct without a `drop` stays as it is: what it views may outlive it.

Run on 2026-12-24: the audit's way round does not hold. With the slice in a private field, a method that says `in self`, or `tie @lent = m_pixels` and `in self@lent`, or slices it again, is accepted as well and writes after `unlocked`. So today no safe guard over a slice can be written.
