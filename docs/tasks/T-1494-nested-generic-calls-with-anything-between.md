---
id: T-1494
title: Nested generic calls with anything between them take for ever to check
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-28
---

Found 2026-12-28 by the audit, from a program `dz fix` had made. What T-0844 left: it remembers the type of an argument that is a call,
and an argument with a call *in* it was still checked twice at each level.

```dz
fn copy<T: Clone>(v: &T) -> T { return v.clone() }

fn main() {
    let v = Vec3{ x: 1.0, y: 0.0, z: 2.0 }
    let a = v * (v + v * (v + v * (v + v * (v + v * (v + v * (v + v))))))
    let b = copy(&copy(&copy(&copy(&v))))
    let c = v.clone().clone().clone()
}
```

`dz check`, a release build, by how many are nested:

| | 8 | 16 | 24 |
|---|---|---|---|
| `v * (v + …)` | 1.3 s | more than 12 s | more than 12 s |
| `copy(&…)` | 0.2 s | 0.6 s | more than 12 s |
| `id(1 + …)` | 0.2 s | 0.5 s | more than 12 s |
| `.clone()` | 0.2 s | 0.3 s | more than 12 s |

The editor checks on every key, so a formula of vectors six deep is already felt there. Each now takes 0.2 s at any of these depths.

## Done (2026-12-28)

`expr_quiet`, a second look at an expression for its type alone, remembers what it found for any expression with others in it, by the
names in scope, as T-0844 did for a call. Test: `tests/run/nested_calls`, each of the four 24 deep.

**Still twice at each level**: a block, an `if` or a closure in a generic call in another (16 deep takes 1 to 2 s), since the names in
scope are others there each time it is entered.

## Where the code is

| What | Where |
|---|---|
| `expr_quiet`, `probe` | `crates/dz_check/src/check/exprs.rs` |
| `quiet_types`, `env`, `new_env` | `crates/dz_check/src/check.rs` |
| who asks: a generic's arguments, an operator's right side, a receiver, a place | `generics.rs`, `operators.rs`, `for_loop.rs` (`has_own_method`), `places.rs` in `crates/dz_check/src/check/` |
