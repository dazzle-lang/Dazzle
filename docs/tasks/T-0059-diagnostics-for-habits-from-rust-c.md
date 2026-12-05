---
id: T-0059
title: Diagnostics for habits from Rust and C++
milestone: M20
status: open
kind: feature
area: llm-tooling
---

**Diagnostics for habits from Rust and C++.** A model will keep writing
`Result<T, E>`, `Option<T>`, `x?`, `try`/`catch`, `use std::…`, `#include`, `nullptr`,
`auto`, `Foo::new()`, `p->x`. (`impl Foo { … }` without a trait was on this list until
r180 made it the way to write a struct's methods outside its body, D-0139.) The parser already
recovers from these; it should name the habit and give the Dazzle spelling ("this is
Rust's `?`; in Dazzle write `f() or return`", §9.5), with a fix where it is mechanical.
One diagnostic per position (invariant 6). Each one gets a `tests/errors` file.

**Met in a review on 2026-11-29**, by someone writing a first program from the primer:

- `bump()` inside a method, for `self.bump()`, C++'s habit: **answered** by
  [T-0305](T-0305-six-spellings-that-do-two-jobs.md) (row 4): `DZ0301`'s help now says
  "`bump` is a method of this type: a method is called on `self`" (checked 2026-12-05).
- `map.get("k")` on a `HashMap<String, V>`, Rust's habit: `DZ0501` wants a `&String` and
  does not name `get_str`. **Still so** on 2026-12-05: the error has no help at all.
- `x or return` on a `T?` in a `!->` function, Rust's `?` on an `Option`: **answered** by
  [T-0303](T-0303-dz0516-on-optional-or-return-in.md) (done 2026-11-29).
- `default` spelt `else` in a `switch`, and a union's empty variant written bare: both
  already answered well, by `DZ0201` and `DZ0551`.

**Met growing the roguelike on 2026-12-01** (T-0138's quests):

- `a ^ b` for xor, C's, C++'s and Rust's spelling. In Dazzle `^` is a pointer's (§2.4)
  and xor is `^^`, but `Rng(seed ^ 0x9e3779b97f4a7c15)` says only `DZ0201` "expected `)`
  to close the argument list, found `0x9e3779b97f4a7c15`". It should name the habit: "this is
  xor in C and Rust; in Dazzle write `^^`", with the fix, where `^` is followed by an
  operand on the same line.

**Met the same day** (T-0138's aimed spells):

- A Rust closure, `let apart = |p: Point| -> i32 { … }`, for a helper that reads the
  function's locals. Dazzle has no closures yet (T-0259, D-0112), and this gets `DZ0203`
  "expected an expression, found `|`" and `DZ0201` at the parameter: two diagnostics for one
  mistake, and neither says what `|…|` is. It should say one thing: "closures are not in
  Dazzle yet (T-0259); write a function, or a method taking what it reads". The game wrote
  `nearest_of`, a method.

**Checked 2026-12-05:** the xor and closure cases are still as described (`seed ^ 0x9e37`
gives `DZ0201` "expected end of statement", and `|p: i32| -> i32 { p }` still gives
`DZ0203` and `DZ0201`).
