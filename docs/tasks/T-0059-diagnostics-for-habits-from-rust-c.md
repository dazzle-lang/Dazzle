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

- `bump()` inside a method, for `self.bump()`, C++'s habit: `DZ0301` says "cannot find
  value" and nothing about `self`, though a field is in scope bare
  ([T-0305](T-0305-six-spellings-that-do-two-jobs.md), row 4).
- `map.get("k")` on a `HashMap<String, V>`, Rust's habit: `DZ0501` wants a `&String` and
  does not name `get_str`.
- `x or return` on a `T?` in a `!->` function, Rust's `?` on an `Option`:
  [T-0303](T-0303-dz0516-on-optional-or-return-in.md).
- `default` spelt `else` in a `switch`, and a union's empty variant written bare: both
  already answered well, by `DZ0201` and `DZ0551`.

**Met growing the roguelike on 2026-12-01** (T-0138's quests):

- `a ^ b` for xor, C's, C++'s and Rust's spelling. In Dazzle `^` is a pointer's (§2.4)
  and xor is `^^`, but `Rng(seed ^ 0x9e3779b97f4a7c15)` says only `DZ0201` "expected `)`
  to close the argument list, found `0x9e3779b97f4a7c15`". It should name the habit: "this is
  xor in C and Rust; in Dazzle write `^^`", with the fix, where `^` is followed by an
  operand on the same line.
