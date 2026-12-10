---
id: T-0455
title: if let takes the patterns let does: if let (x, y) = text.split_once(" ")
milestone: M14
status: done
kind: feature
area: language
---

**Decided by the user on 2026-12-07: `if let` takes the patterns `let` does.** Found by T-0138's
console (feature 3): `if let (name, args) = text.split_once(" ") { … }` does not parse,
"expected a name, found `(`", since `if let` binds one name (§10.1, §9.4) where `let` takes a
tuple apart (`let (name, args) = … or (text, "")`). The console bound the pair and took it apart
on the next line.

**What to build.** The binding of `if let` is a pattern, as `let`'s is: a tuple of names, `_`,
and `&v` and `mut v` as each binds today, nested. It still takes the value out of a `T?`, a `^T`
or a handle, and the pattern applies to what is inside. A language change: a §21 row, §10.1 and
§9.4 saying it, cases in `tests/parse/`, `tests/workspace/typed/` (a tuple taken apart, `_`,
`&` on one part) and `typeerrors/` (a pattern of the wrong shape for the value inside), and the
website's tour where it shows `if let`.

**Open while building, for the user if it comes up:** whether a refutable pattern (a `case`'s
`Circle(c)`) belongs in `if let` too, which would make it a one-arm `switch`; this task is only
the patterns `let` itself takes, which cannot fail.

| Where the code is | |
|---|---|
| `if` and `if let` parsed | `crates/dz_parse/src/expr.rs` (`parse_if`) |
| `let`'s patterns parsed | `crates/dz_parse/src/` (the `let` statement's pattern) |
| The rule | spec §10.1 (`docs/spec/10-statements-and-control-flow.md`), §9.4 (`09-errors-and-absence.md`) |
| Where it was met | `examples/roguelike/game/src/console.dz`; T-0138's "A console of commands" |

**Done 2026-12-10 (r248).** Tuples, `_`, nesting and `mut`, by `let`'s own code; `&` before a pattern refused. Nested tuple `let`s, which gave invalid C, fixed with it. The refutable-pattern question above did not come up. The console (`examples/roguelike/game/src/console.dz`) can now drop its two-step form; left to T-0138.
