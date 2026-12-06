---
id: T-0059
title: Diagnostics for habits from Rust and C++
milestone: M20
status: done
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

**Done 2026-12-06.** Each habit is named at the diagnostic it already got, with no new code,
and `dz fix` makes the respellings that are only that:

| Written | Code | Says, and the fix |
|---|---|---|
| `Result<T, E>`, `Option<T>` | DZ0301 | `!-> T` and `or`; `T?` |
| `Vec<T>`, `std::vector` and C++'s other `std` names | DZ0301 | `List<T>` (offered), and `std`'s own name for each |
| `nullptr`, `NULL`, `None`, `Some`, `Ok`, `Err` | DZ0301 | `null` or `none`; `None` to `none` (certain); a plain `return x`; `return error(…)` |
| `x?` | DZ0201 | `or return` (certain, where the statement ends there); inside an expression, the parenthesised form |
| `try { … } catch (e) { … }` | DZ0201 | `or { e -> … }` after the call; one diagnostic for the whole |
| `match x { … }` | DZ0201 | `switch` with `case`; one diagnostic for the whole |
| `auto x = …` | DZ0201 | `let` (certain), and read as the `let` |
| `p->x` | DZ0201 | `.` (certain), and read as `.` |
| `a ^ b` | DZ0201 | `^^` (certain), and read as xor; `p^ - 1` and `p^(x)` stay dereferences |
| `use std::…` | DZ0202 | `dazzle.toml`'s dependencies, and `import a::{ B }` |
| `#include`, `#pragma`, `#import`, `#define` | DZ0601 | the recipe's `import`; `const` or a `macro` |
| `Foo::new()` | DZ0305 | `Foo(…)` or `Foo{ … }` |
| `map.get("k")` on a `HashMap<String, V>` | DZ0501 | `get_str`, `contains_str`, `remove_str` |

The closure case is [T-0425](T-0425-rust-closure-p-says-dazzle-fn.md): closures were being
built in another session ([T-0259](T-0259-closures-for-parallel-loop-bodies-first.md)), and the habit names their syntax.

## Where the code is

| What | Where |
|---|---|
| `?`, `auto`, `match`, `try` | `parse_stmt` and `expect_statement_end`, `crates/dz_parse/src/stmt.rs`; `?` inside an expression, `expect_in`, `lib.rs` |
| `->`, `^` as xor | `parse_postfix`, `caret_is_xor` and the infix loop, `crates/dz_parse/src/expr.rs` |
| `use` | the top-level loop, `crates/dz_parse/src/item.rs` |
| Names: `Result`, `Vec`, `nullptr`, `std::vector`, `Foo::new` | `habit` and `cpp_std`, `unresolved`, `unknown_member_of_module` and `check_members`, `crates/dz_resolve/src/walk.rs` |
| `#include` | DZ0601, `crates/dz_macro/src/lib.rs` |
| `get("k")` | `expect`, `crates/dz_check/src/check.rs` |
| Tests | `tests/errors/habit_*.dz`; `habits_from_rust_and_cpp_are_respelled`, `crates/dz/tests/fix.rs` |

