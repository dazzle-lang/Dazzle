---
id: T-0425
title: A Rust closure |p| … says Dazzle's is fn(p) { … }
milestone: M20
status: done
done: 2026-12-06
kind: feature
area: llm-tooling
---

**Needs no input once [T-0259](T-0259-closures-for-parallel-loop-bodies-first.md) has landed.** Left from
[T-0059](T-0059-diagnostics-for-habits-from-rust-c.md) on 2026-12-06, the one habit of its
list not named, because closures were being built in another session at the time.

**What it is.** A Rust closure, `let apart = |p: Point| -> i32 { … }`, met growing the
roguelike on 2026-12-01, gets `DZ0203` "expected an expression, found `|`" and `DZ0201` at
the parameter: two diagnostics for one mistake, and neither says what `|…|` is.

**What it would take.** Compiler work only. Where an expression is expected and `|` starts
one (`|p| …`, `|p: T| -> U { … }`, `|| …`), one diagnostic: "this is Rust's closure;
Dazzle's is written `fn(p: Point) -> i32 { … }`" (spec §7.8, D-0112), and recovery past the
closure, to its body's end, so nothing else is said about it. A fix where it is mechanical:
`|a, b| { … }` to `fn(a, b) { … }`. A `tests/errors` file pins the one code.

**Done (2026-12-06).** `|a, b| …`, `|p: T| -> U { … }` and `|| …` are one `DZ0201`, "`|p| …` is
Rust's closure; Dazzle's is `fn(p) { … }`", and the closure is read as the Dazzle one it
means, an expression body as `{ return … }`, so nothing after it is reported and the rest of
the program is checked. The fix is certain and rewrites it so: `|x| x + step` becomes
`fn(x) { return x + step }`. A body that returns nothing, `|| println!("ran")`, becomes
`fn() { return println!("ran") }`, which Dazzle accepts; a parser cannot tell the body's
type, so it does not try to tell the two apart.

## Where the code is

| What | Where |
|---|---|
| Where an expression starts | `parse_primary`, `crates/dz_parse/src/expr.rs`; the other habits, `parse_stmt` in `stmt.rs` and `parse_postfix` in `expr.rs` |
| Rust's closure, its diagnostic and its fix | `parse_rust_closure`, `crates/dz_parse/src/expr.rs` |
| The other habits' tests | `tests/errors/habit_*.dz`; `habits_from_rust_and_cpp_are_respelled`, `crates/dz/tests/fix.rs` |
| This one's tests | `tests/errors/habit_rust_closure.dz`; `a_rust_closure_is_respelled_as_dazzle_s`, `crates/dz/tests/fix.rs` |
