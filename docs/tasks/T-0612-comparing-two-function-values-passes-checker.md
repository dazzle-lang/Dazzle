---
id: T-0612
title: Comparing two function values passes the checker and fails in the C backend
milestone: none
status: done
kind: bug
area: codegen
---

`f == g` on two values of a function type is accepted by `dz check`, and `dz build` then
refuses it as `DZ0801`, "comparing Fn { … }: the C backend does not build this yet", a gap in
the compiler shown with the `Ty`'s debug print:

```dz
fn depth(n: i32) -> i32 {
    return n
}

fn main() {
    let f = depth
    println!("{}", f == f)
}
```

The spec says nothing of comparing function values. Either it is not allowed, and the
checker refuses it with a code of its own (and `typeerrors` gets the case), or it compares the
two C function pointers, which says whether they name the same function, and the spec says so
in §5 with a `typed` case and a run program. Which one is the user's call; refusing it is the
smaller change, and nothing in `std`, the examples or the corpus compares two.

Found on 2026-12-12, while T-0578's program was written.

## What was done (2026-12-12)

Compared, not refused (the user's call, D-0167, r261). Two plain `fn` values compare with `==`
and `!=` and are equal when they name the same function, which the C backend writes as two
function pointers compared. A function value is never null: an absent one is a `(fn(…) ->
T)?`, compared with `none`, as it already was. §5.4 says so, and that two functions of
identical code may compare equal where the linker folds them (MSVC's `/OPT:ICF`). Two `view
fn` values are `DZ0922`, a code of its own with a `dz explain` entry, since one may hold a
closure and what it captured; `<` on functions is `DZ0514`.

`tests/run/function_values_compared` runs them; `typed.dz`'s `same_function` and `errors.dz`'s
`same_view` and `ordered_functions` are the pair.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, the comparison operators | `view fn` and order refused |
| `crates/dz_c/src/lower.rs`, the comparison of two values | `Ty::Fn { view: false, .. }` |
| `crates/dz_diag/src/codes.rs`, `explain/check.md` | `DZ0922` |
