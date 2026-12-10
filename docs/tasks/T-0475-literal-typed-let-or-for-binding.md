---
id: T-0475
title: A literal-typed let or for binding is i32 though its uses want another type
milestone: M20
status: open
kind: design
area: language
---

**Part 1 is done (2026-12-10); part 2 is the user's call**, since it would change a
`[DECIDED]` rule. The user was unsure about it on 2026-12-10, asking whether it would cost
the loop speed: it would not (the type is found at compile time; the loop is the same C),
so the question is only clarity and checker complexity. Left open.

Found 2026-12-07 in an agent run that wrote a predator–prey simulation in Dazzle from a
spec (`~/Documents/llm-bench/ecosim-dz`). Its tests looped over ticks with `for t in 1..20`
and passed `t` to functions taking a `u64`, which gave 8 DZ0501 errors at once. It fixed
them by writing `1..(20 as u64)`. The same holds for `let`:

```dz
fn take(t: u64) -> u64 {
    return t
}

fn main() {
    let mut s: u64 = 0
    for t in 1..20 {
        s += take(t)     // DZ0501 expected `u64`, found `i32`
    }
    let k = 7
    s += take(k)         // DZ0501 expected `u64`, found `i32`
    println!("{}", s)
}
```

This is the rule as decided: §2.5 says an untyped literal takes its type from the
surrounding expression, and defaults to `i32` where there is none. In `for t in 1..20` and
`let k = 7` there is none, so the binding is `i32`, and its later uses do not count. Rust
infers the type from the uses, so code written as in Rust, which is how an agent writes
Dazzle at first, meets this in every loop over a counter that is not `i32`.

**Part 1 (needs no input): the help points at the literal.** Today DZ0501's help says to
write `... as u64` at the use, which is right but puts a cast where none is needed. Where
the `i32` value is a local whose type came from §2.5's default (a `let` with no annotation, or
a `for` over a range of untyped literals), add a secondary label at that literal saying
"`t` is `i32` because `1..20` had nothing to type it", and help to write the type there:
`for t in 1u64..20` or `let k: u64 = 7`. `dz fix` applies it where the binding has only
uses that want the one type. Add a `tests/errors/` case for the `for` and the `let`.

**Part 2 (the user's call): let a binding's uses type its literal.** A local bound to an
untyped literal stays untyped until its first use that wants a type, as Rust does within a
function. This changes what §2.5 says and is a §21 row. It is the larger change: the
checker types bodies in one pass today, and the literal's overflow check (§2.5) moves to
where the type is found. Recommended only if part 1 is not enough in the next agent runs.

## Where the code is

| What | Where |
|---|---|
| The default for an untyped literal | `Ty::defaulted` in `crates/dz_hir/src/ty.rs`; a `let` takes it in `element_read`, a range in the `ExprKind::Range` arm of `Body::expr` (`crates/dz_check/src/check.rs`) |
| Part 1: what a literal typed, and the help | `LiteralTyped`, `note_literal_typed`, `literal_typed_mismatch` and `settle_literal_typed` in `crates/dz_check/src/check.rs`; tested by `tests/errors/literal_typed_binding_wants_another_number.dz` and `fix_types_a_literal_where_every_use_wants_one_type` in `crates/dz/tests/fix.rs` |
| DZ0501's "no implicit numeric conversions" help | `expect` in `crates/dz_check/src/check.rs`; the operator's, `INVALID_OPERANDS`, in `Body::binary` |
| The rule | `crates/dz_hir/src/ty.rs` (the doc comment near line 1129); spec §2.5, §5.1 |
