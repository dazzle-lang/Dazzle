---
id: T-1495
title: dz fix writes .clone() 32 times where a & is given for a value
milestone: M22
status: done
kind: bug
area: diagnostics
filed: 2026-12-28
---

Found 2026-12-28 by the audit, breaking programs at random and running `dz fix` on them. A **tool damages a program**, after one of the
commonest mistakes there are:

```dz
fn total(xs: List<i32>) -> usize { return xs.len() }

fn main() {
    let xs = List<i32>()
    println!("{}", total(&xs))
}
```

`DZ0402` says `write .clone() for a copy`, and its fix puts that after the argument: `total(&xs.clone())`, which is a `&` of the copy and
the same mistake. `dz fix` does it again on each of its passes and leaves

```dz
    println!("{}", total(&xs.clone().clone().clone().clone()…))    // 32 of them
```

The editor's quick fix is the same edit. Seen with `&xs`, `&(xs)` and `&xs` as an arm of an `if`; `total(r)`, where `r` is a reference,
is put right.

**Should be** `total(xs.clone())`: the `&`, and a `mut` after it, taken away and `.clone()` added. Any other expression that binds looser
than a `.` (an operator, `or`, `as`) wants brackets, `(…).clone()`.

**Done 2026-12-28.** The `&` goes, with a `mut` and its parentheses, and `.clone()` is written after what it was of; what a `.` would take only the end of, `q or r`, is put in parentheses. T-1374 was another fix written on every pass.

## Where the code is

| What | Where |
|---|---|
| the edit, `.clone()` put at the end of the span | `clone_fix` and `cloned` in `crates/dz_flow/src/lib.rs` |
| the second place that writes one | the fix "clone it where it moved" in the same file, whose span is a name's |
| the passes | `dz fix` in `crates/dz/src/` |
