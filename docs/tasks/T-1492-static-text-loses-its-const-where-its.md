---
id: T-1492
title: Static text loses its const where its type is worked out, but for a let
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-28
---

Found 2026-12-28 by the audit, putting every kind of value in every container (T-0874). Needs the owner's word, since §5.3 names
only the `let`.

```dz
struct Kind { pub name: const &str }

fn named(n: i32) -> const &str { return if n == 0 { "orc" } else { "elf" } }
fn same<T>(t: T) -> T { return t }

fn main() {
    let a = named(1)
    let r1 = Kind{ name: a }                                   // right: a `let` keeps the type

    let pair = (named(0), 3)
    let r2 = Kind{ name: pair.0 }                              // DZ0501: a `&str`, which may die
    let row = [named(0), named(1)]
    let r3 = Kind{ name: row[0] }                              // DZ0501
    let two = if pair.1 == 2 { named(0) } else { named(1) }
    let r4 = Kind{ name: two }                                 // DZ0501, and so with a `switch`
    let r5 = Kind{ name: same(named(0)) }                      // DZ0517: `T` is a `&str`, a view
}
```

§5.3: "A `let` with no type keeps a `const &str` value's type", and "it reads as a `&str` wherever a `const &str` is not wanted".
A tuple, an array, the arms of an `if` or a `switch` and an inferred `T` go by the second rule, since nothing wants anything there.
Writing the type out is a way round each, `let pair: (const &str, i32) = …`, `same<const &str>(…)`, but the message says that the
text may die, which is not so, and a person has no reason to think that a tuple forgets what a `let` keeps.

**Recommended:** they keep it as a `let` does: an element of a tuple or an array, the value of an `if` or `switch` whose arms all
have it, and an inferred `T`. A bare literal stays a `&str`, as now, so `let mut label = "none"` can still take any text and
`same("x")` is still refused. What it could break: `let mut row = [named(0)]`, and then `row[0] = s.as_str()`, which is right today,
and would want `let mut row: [1]&str`. As a `let mut x = named(0)` does already.

**Done 2026-12-28**, as recommended (D-0277, r525). `tests/run/static_text_kept` has every place, and that reading one as a `&str`, in a tuple, an
array or a slice, is as it was. A `const &cstr` and a `const &[]T` are still kept by a `let` alone: the question was of text.

## Where the code is

| What | Where |
|---|---|
| what is checked so that it keeps it | `own_expr` and `own_quiet` in `crates/dz_check/src/check/exprs.rs` |
| what a `let` keeps | the `let` statement in `crates/dz_check/src/check/stmts.rs` |
| where one not wanted becomes a `&str` | the `Ty::ConstStr` test near the start of `expr`, `crates/dz_check/src/check/exprs.rs` |
| a tuple's and an array's elements | `crates/dz_check/src/check/aggregates.rs` |
| `T` from an argument | `solve_call` and `solve_told` in `crates/dz_check/src/check/generics.rs` |
| two arms, one of them static | `join` in `crates/dz_hir/src/ty.rs` |
