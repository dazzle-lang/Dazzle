---
id: T-0646
title: A pattern test is an expression, x is pattern
milestone: none
status: open
kind: design
area: language
---

A design for the user. A review of the docs on r/Compilers (2026-12-12) named `if let` as
copied from Rust "despite there existing more modern alternatives (if let vs is)". On
2026-12-14 the user asked what `is` is and had this filed.

## What `is` is

`subject is pattern` is a `bool` expression that tests a pattern, with the subject written
first; a name the pattern binds is in scope where the test is known to have passed. C# has it
(`x is Foo f && f.y > 3`), Kotlin has it for type tests, and it was proposed for Rust as an
alternative to the let-chains of its 2024 edition. In Dazzle it would read:

```dz sketch
if world.find_player(7) is &p && p.hp > 0 { heal(p) }
if state is Walking(w) && w.speed > 2 { run() }
let grounded = !(state is Falling(_))
assert(cmd is Quit)
```

Today the first two are an `if let` or a `switch` with an `if` inside it, and the third is
`state.kind() == .Falling` (§7.5). Its order is `or`'s: the subject, then what to do with it.

## What it would need

- **Scope of a binding:** to the right of `&&` and in the `if`'s body; never after `||`,
  under `!`, or in the `else`.
- **Binding modes** as `if let` and `case` have them (§9.4, §10.3): `p` a copy, `&p` a
  reference where the value lives, `&mut p` a writable one.
- **A fallible `!->` call is refused**, as `if let` refuses one (`DZ0529`), so an error is
  never dropped unseen (§9.5).
- **Precedence** in §11.1: tighter than `&&` and `||`, looser than comparison, and
  non-associative.

## Questions for the user

1. **Replace `if let`, or sit beside it?** The review's point was one way, not two. If it
   replaces it, `dz fix` rewrites every `if let`.
2. **An optional's value.** `x is p`, with `p` a plain name, reads oddly; C# writes `x is var
   p`. Options: `x is p`, `x is some(p)`, or `if let` kept for optionals only.
3. **`case` guards** (`case Walking(w) if w.speed > 2`), the same need inside a `switch`:
   with this, or apart?
4. **`while x is p`**: the spec has no `while let` (checked 2026-12-14), so `is` would give
   loops one, `while queue.pop() is job { run(job) }`.

## Where the code is

| Where | What |
|---|---|
| `crates/dz_parse/src/expr.rs`, the Pratt table (§11.1) and `parse_if` (~778) | where `is` would parse |
| `crates/dz_lex/src/token.rs`, the keyword table | `is` is not a keyword yet |
| `crates/dz_hir/src/lib.rs`, `ExprKind::IfLet` (~676) | what `if let` lowers to; `is` could lower to the same |
| `crates/dz_check/src/check.rs`, `switch` (~13292) and `IF_LET_FALLIBLE` | the binding modes and the fallible-call refusal |
| `crates/dz_flow/src/` (`placement.rs`, `storing.rs`, `no_heap.rs`, `release.rs`, `rc_writes.rs`), `crates/dz_c/src/lower.rs` | every pass that matches `IfLet` |
| `docs/spec/09-errors-and-absence.md` §9.4 *`if let`*, `10-statements-and-control-flow.md` §10.1, §10.3, `11-operators.md` §11.1 | the rules to change |
