---
id: T-0557
title: A function whose last statement is panic!("…") with nothing to format was said not to return
milestone: M5
status: done
kind: bug
area: flow
---

**Met on 2026-12-11** writing the roguelike's bestiary (T-0138): a function that returns in a
loop and ends with `panic!("none")` was `DZ0405`, "does not return on every path". With
something to format, `panic!("{} is odd", x)`, it was accepted.

**Why.** `panic!` is `Never` (spec §9.8), and the definite-return walk in `dz_flow` takes a
`Never` expression as the end of its path. A `panic!` with no holes is checked into a bare
`Builtin { name: "panic" }`, and the walk's arm for builtins read their arguments and said
the path went on, before the fallback that looks at the type was reached. One with holes is
built differently and was never affected.

**Done 2026-12-11**: the builtins' arm says a path ends where the builtin's type is `Never`.
`tests/workspace/typed/src/panics.dz` has both forms, which the flow suite checks clean.

**The "implement the trait" fix's stub changes with it** (the user's call, 2026-12-11). Its body
is `panic!("not implemented")`, and a test of 2026-09-14 pinned that a returning method's stub
kept DZ0405 until written, which held only because the stub had nothing to format. A stub
now checks clean and panics if it is called, as a void method's stub always did: nothing is
silently wrong. `dz_lsp`'s test is `a_stub_for_a_returning_method_panics_until_it_is_written`.

## Where the code is

| Piece | Location |
|---|---|
| The definite-return walk, its builtins' arm | `crates/dz_flow/src/lib.rs`, `fn expr`'s `Builtin` arm |
| `panic!` checked to a builtin | `crates/dz_check/src/check.rs`, `format_macro` (`"panic"`) |
| The tests | `tests/workspace/typed/src/panics.dz`; the stub, `crates/dz_lsp/tests/ide.rs` |
| The stub the fix writes | `crates/dz_check/src/check.rs`, `"not implemented"` |
