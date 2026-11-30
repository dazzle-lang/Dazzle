---
id: D-0134
title: A slice answers `len()`, and arithmetic on literals takes `let`'s type for a method
status: decided
---

**Decided, 2026-11-30, r173: spec §5.3 and §2.5.** The user's call, on rows 6 and 7 of
[T-0308](../tasks/T-0308-dz-fix-writes-clauses-one-call.md), from the roguelike
([T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md)).

**Row 6: a slice answers `len()` and `is_empty()`.** A `List`'s length was `len()`, a
slice's only the field `len`, so `actors.len()` on `world.actors.values()` was "`usize` is not
callable". The repository's programs write `.len()` 237 times and the field 34: `len()` is
what people reach for. `std`'s `Elements`, which gives a slice `get` and `slice`, now gives
`len()` and `is_empty()` too. The field stays.

**Row 7: what was asked was there.** The row said integers have no `signum`. They have
`sign()`, -1, 0 or 1, and so do floats; nobody found it, since `n.signum()` said "`i32` has no
field `signum` — not a struct". Not a second name for it: the message now says
"`i32` has no field or method `signum`" and offers the nearest a number has, `sign`.

**And the case that stopped `sign()` being found:** `(3 - 3).sign()` was refused, since a
method's receiver made of literals was given a type only when it was one literal (`5.hash()`
was already `i32`'s). Arithmetic on literals alone now takes the type `let` would give it,
`i32` or `f64`, as one literal did.
