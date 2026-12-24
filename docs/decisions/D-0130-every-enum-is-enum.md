---
id: D-0130
title: Every enum is `Enum`, the way back from a number or a name
status: decided
---

**Decided, 2026-11-29, r170: spec §7.4.** The user's call, from the roguelike
([T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md)): of the methods, an `as?`
operator, or `from_value` alone, the user chose the methods.

**The question.** An enum turns into a number with `as`, and nothing turned a number back:
`as` refuses, since a number may name no variant (D-0094). A program that saves an enum as
text writes a `switch` back for each one; the roguelike's save had five of them, 150 lines
of `case 3 { Kind::Orc }`, and nothing listed an enum's variants or named one.

**Decided.** `std` has a trait, `Enum`, that every enum declared in Dazzle implements with
nothing written, as it implements `Eq`, `Hash` and `Ord` (D-0054):

```dz
pub trait Enum {
    fn from_value(value: i64) -> Self?   // none when no variant has it; the first if two do
    fn from_name(name: &str) -> Self?    // the declared name, exactly
    fn variants() -> const &[]Self       // in declaration order
    fn name(&self) -> const &str         // the declared name
}
```

So `Kind::from_value(n)`, `Kind::from_name(s)`, `Kind::variants()` and `k.name()` need no
`impl`, and a generic body bounded by `E: Enum` has all four.

- **No `impl Enum` may be written** (`DZ0908`), for an enum or anything else: the functions
  are written by the compiler from the variants, and a struct or union is not a set of named
  numbers.
- **An enum from a C or C++ header has none of it.** Its C++ is the header's, which has no
  functions beside it; such a call is `DZ0305`, as for any member the type does not have.
- **`as` is unchanged.** It still refuses an integer to an enum; `from_value` is the checked
  way, and says no with `none`.
- **`Kind::name` without a call is still the type's name** (§5.5's query); `k.name()` is the
  variant's. They differ by `::` against `.`, as everywhere else (§3.3).

**Changed by D-0231** (2026-12-24): `from_value` takes a value of any integer type,
`fn from_value<N: Integer>(value: N) -> Self?`, where it took the `i64` above, so a `u64` past
`i64`'s range needs no cast either.

**Not done.** A union's `kind()` and `Shape::Kind`, which §7.5 describes,
are a separate gap ([T-0319](../tasks/T-0319-union-kind-its-kind-enum-which.md)).
