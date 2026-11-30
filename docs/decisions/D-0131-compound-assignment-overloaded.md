---
id: D-0131
title: Compound assignment is overloaded on its own, so `out += format!(…)` appends
status: decided
---

**Decided, 2026-11-29, r171: spec §11.2.** The user's call, from the roguelike
([T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md)): of `+=` on `String`, a
`write!` macro, or both, the user chose `+=`.

**The question.** Writing text a piece at a time was
`out.push_str(format!("…", …).as_str())`, thirty times in the roguelike's save code. §11.2
said `a += b` desugars to `a = a + b` and is not overloadable on its own (`[PROPOSED]`), and
the checker took it for numbers alone, so not even a `Vec3` with an `Add` had `+=`.

**Decided.**

- **On numbers, `+=` is unchanged**, the machine's own.
- **On any other type it is a trait's method**: `AddAssign`, `SubAssign`, `MulAssign`,
  `DivAssign`, `RemAssign`, each `fn x_assign(&mut self, rhs: Rhs) kills self`, which
  changes the value in place. A type takes on the right what it implements the trait for.
- **`String` implements `AddAssign` for `&str`, `String` and `char`**, so `out += "x"`,
  `out += format!(…)` and `out += '\n'` append.
- **A type with `Add` does not get `+=` from it.** Building a new value and assigning it is
  not what `+=` says, and would read the place twice; a type that wants both writes both.
- **The value is evaluated before the place**, as for every assignment (§18.49): the checker
  holds it in a local no source can name, then calls the method on the place.
- **A clause**: the trait says `kills self`, the most an implementation may kill (§6.7), and
  an implementation names what its body kills, `kills self@text` for `String`'s.

**Not chosen.** A `write!` macro, which formats into `out` with no temporary `String`, is
faster where it matters and needs no operator rule. It can come later on its own.

**Found on the way.** `out.push_str(format!(…))` already worked, with no `.as_str()`: a
`String` passed where a `&str` is wanted converts (`ImplicitAs<&str>`, D-0093). Nothing in
the primer said so.
