---
id: D-0141
title: take and replace in std, and a reference to an optional compares with none
status: decided
revises: D-0106
---

**Decided, 2026-11-30, by the user: spec §6.4, §9.4, §14.4, r182.** Two rows of
[T-0327](../tasks/T-0327-what-growing-roguelike-met-no-take.md), met growing the roguelike
(T-0138), each the user's choice among the options put.

**`take` and `replace` in `std`** (row 1). A field behind `&mut` is never moved out of, since
a move resets its source and the source is the caller's (`DZ0402`); putting a level away
copied its map. Of a `std` function pair, a flow rule letting a move be followed by a write,
or leaving it, the user chose the pair, as Rust's `mem::take` and `mem::replace`:

- `pub fn take<T>(x: &mut T) -> T in x@home kills x`: the value, `x` left at its defaults,
  which `T` must have where it is called (§6.2); `DZ0590` names the call, not `std`'s body;
- `pub fn replace<T>(x: &mut T, v: T) -> T in x@home kills x sends v to x`: the value, `v`
  put in its place, for a type with no defaults too.

`kills x` is what keeps it safe: a reference into the old value ends with the call. Written
in `std` with `move_out` and `construct` through a pointer, as a container moves its elements
(§14.3). `D-0106` proposed `take(self.name)` and left it to the implementation; this is it,
taking `&mut`.

**A reference to an optional compares with `none`** (row 2). `kept[i] != none` on a
`List<Level?>` was `DZ0521`: `kept[i]` is a reference to the optional, and `none` asked for
an optional. The user chose to make it valid, over keeping it an error with a better
message: comparing with `none` reads through the reference, as comparing with a value does
for a number (§5.2). Only `==` and `!=` with `none`.

**Not decided here:** row 3 of T-0327, `&Key == Key`'s help, was a message only.
