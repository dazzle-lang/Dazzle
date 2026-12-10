---
id: T-0475
title: A literal-typed let or for binding is i32 though its uses want another type
milestone: M20
status: done
kind: design
area: language
---

**Done 2026-12-10, r250.** Part 1 (the help points at the literal) landed first; the user
then chose part 2 the same day: a binding of a bare number takes the type its first use
wants. It replaced part 1's `dz fix`: a use whose type the number can take now types it, so
the only mismatches left from the literal are those no edit at the literal fixes (a float
wanted of a range, an integer of `1.5`), said without one, and a later use disagreeing with
the first, said from the first.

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
| Part 1: what a literal typed, and the help | `LiteralTyped`, `note_literal_typed`, `literal_typed_mismatch` and `settle_literal_typed` in `crates/dz_check/src/check.rs`; its message from the literal kept for what a use cannot type |
| DZ0501's "no implicit numeric conversions" help | `expect` in `crates/dz_check/src/check.rs`; the operator's, `INVALID_OPERANDS`, in `Body::binary` |
| Part 2: the wants, and the body checked again | `want_literal_type` (from `expect`, `want_from_operand`, assignment), `note_operand_reads`, `literal_retypes`, and the loop in `function_body`, all in `crates/dz_check/src/check.rs`; the `let` and range arms take `literal_types`; `Hir::pop` drops the first check's body. Tested by `tests/run/literal_bindings`, `tests/errors/literal_binding_typed_by_its_first_use.dz`, typed.dz's `literal_bindings`, errors.dz's `literal_binding_two_uses` |
| The rule | `crates/dz_hir/src/ty.rs` (the doc comment near line 1129); spec §2.5, §5.1 |
