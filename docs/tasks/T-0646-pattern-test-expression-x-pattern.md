---
id: T-0646
title: A variant test is an expression, x is Variant(p), beside if let
milestone: none
status: open
kind: feature
area: language
---

A review of the docs on r/Compilers (2026-12-12) named `if let` as copied from Rust
"despite there existing more modern alternatives (if let vs is)". On 2026-12-14 the user
asked what `is` is, had this filed, and settled it the same day. Not built yet.

## What is agreed

**`subject is pattern` is a `bool` expression that tests a union's or an enum's variant**,
with the subject written first, as `or`'s order is. A payload it binds is in scope where the
test is known to have passed. It works wherever a `bool` goes:

```dz sketch
if state is Walking(w) && w.speed > 2 { run() }
let grounded = !(state is Falling(_))
assert(cmd is Quit)
while state is Walking(&mut w) { w.speed -= 1 }
```

Today the first is a `switch` with an `if` inside it, and the second is `state.kind() ==
.Falling` (§7.5). C# has `is` (`x is Foo f && f.y > 3`). It was proposed for Rust as the
alternative to the 2024 edition's let chains, which Rust took instead.

- **Its pattern is a `case` label's** (§10.3): a variant, its payload bound as `case` binds it
  (`w` a copy, `&w` a reference where the value lives, `&mut w` a writable one, which needs
  the subject writable), `_` for a payload not wanted, and `A, B` for several variants
  with no payload. A label of the wrong type is `DZ0501`, as in a `switch`.
- **The scope of a binding** is to the right of `&&`, the `if`'s or the `while`'s body, and
  nowhere else: not after `||`, under `!`, or in the `else`.
- **Precedence** (§11.1): tighter than `&&` and `||`, looser than comparison, and
  non-associative.
- **`is` becomes a reserved keyword** (§2.7), as every keyword is: Dazzle has no contextual
  ones. The roguelike's `Actor::is` (`examples/roguelike/game/src/actor.dz`, called in
  `tactics.dz` and `tests/run/roguelike_sim`) is renamed when this is built.
- A language change when built: a §21 row, §10 and §11.1's text, the grammar (§20), and a
  sentence in §9.4 saying which of the two to use.

## Settled (2026-12-14, the user's calls, the last three as recommended)

1. **Beside `if let`, not replacing it.** `if let` stays as it is: no `dz fix` rewrite, and
   no program written today changes, but `Actor::is`.
2. **An optional keeps `if let`; `is` tests variants only.** Each has its own job: `if let`
   asks whether it is there, `is` what shape it is. `x is p` would be a second spelling of
   `if let p = x` and reads like an equality, and `x is some(p)` would bring in a word
   Dazzle has nowhere else (a present value is the value, §9.1). So `is` on an optional, a
   pointer or a handle is refused, with `if let` as the help. What this costs: `find(7) is &p
   && p.hp > 0` cannot be written; nest the test in the `if let`, or take it out with `or`.
3. **No `case` guards, now or with this.** `if state is Walking(w) && w.speed > 2` covers the
   one-arm case. A guard matters only in a `switch` of several arms, and it would weaken
   exhaustiveness (`DZ0513`), since a guarded arm cannot count toward it. A real program
   that needs one makes it a design of its own.
4. **No `while` rule of its own.** `is` is a `bool`, so `while x is V(p)` works with the
   binding scoped to the body. An optional is drained with `let job = queue.pop() or break`
   inside a `loop` (§14, §22), so there is no `while let` either.

## Where the code is

| Where | What |
|---|---|
| `crates/dz_parse/src/expr.rs`, the Pratt table (§11.1) and `parse_if` (~778) | where `is` would parse |
| `crates/dz_lex/src/token.rs`, the keyword table | `is` is not a keyword yet |
| `crates/dz_hir/src/lib.rs`, `ExprKind::Switch` and its arms | `is` tests what one `case` label tests; it can lower to a `switch` of that arm and a `default` |
| `crates/dz_check/src/check.rs`, `switch` (~13292) | how a label is checked against the subject, and how a payload is bound |
| `crates/dz_flow/src/` (`placement.rs`, `storing.rs`, `no_heap.rs`, `release.rs`, `rc_writes.rs`), `crates/dz_c/src/lower.rs` | every pass that matches `Switch`, where a new node would need a case |
| `examples/roguelike/game/src/actor.dz` (`Actor::is`), `tactics.dz`, `tests/run/roguelike_sim/src/main.dz` | the one use of `is` as a name, to rename |
| `docs/spec/09-errors-and-absence.md` §9.4 *`if let`*, `10-statements-and-control-flow.md` §10.1, §10.3, `11-operators.md` §11.1 | the rules to change |
