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

**`x` left in its own home** (the user, 2026-12-11, [T-0566](../tasks/T-0566-take-leaves-x-empty-in-its.md):
"it shouldn't move to the heap"). The defaults `take` leaves were built where nothing placed
them, on the heap, so a list in a region moved to the heap halfway through its life while
the checker and `dz placements` still named its region. They are built in `x`'s home, as any
value `sends` hands to `x` is (D-0097). Where memory goes is not what a program means, so it
has no §21 row.

**A reference to an optional compares with `none`** (row 2). `kept[i] != none` on a
`List<Level?>` was `DZ0521`: `kept[i]` is a reference to the optional, and `none` asked for
an optional. The user chose to make it valid, over keeping it an error with a better
message: comparing with `none` reads through the reference, as comparing with a value does
for a number (§5.2). Only `==` and `!=` with `none`.

**Not decided here:** row 3 of T-0327, `&Key == Key`'s help, was a message only.
