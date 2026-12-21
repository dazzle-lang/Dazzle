---
id: T-0769
title: A constant array of anything but literals is built at each use, and a slice of it outlives it
milestone: M3
status: open
kind: bug
area: codegen
---

Found 2026-12-21 with T-0767. A constant array of literals is one object in static storage
(T-0438), so a slice of it never dies, and the checks take every constant array to be so. One
whose elements are not all literals is a function in the C, called at each use, and the slice
points into that call's result, a local of the block:

```dz
const N: i32 = 5
const T: [2]i32 = [N, N + 1]

struct P { pub x: i32 }
const Q: [2]P = [P{ x: 1 }, P{ x: 2 }]

fn main() {
    let a = 1
    let mut r: &[]i32 = &[0]
    let mut q: &[]P = &[P{ x: 0 }]
    if a == 1 {
        r = T        // `arr2_i32 t_3 = c1__T();`
        q = &Q       // `arr2_c1_P held_4 = c1__Q();`
    }
    println!("{} {}", r[0], q[0].x)    // both read after their block has ended
}
```

`dz check` accepts it. Safe code, so a hole (spec §1.1).

**What it would take.** Give every constant array static storage in the C, as §5.3 already
has a program believe: an initialiser C can write where the elements fold to constants
(`folded_int`, struct literals of such values), and otherwise an object filled in before
`main`, in §7.7's order for statics. Refusing the slice in the checks instead would turn away
`let r: &[]i32 = T`, which is sound today.

## Where the code is

| What | Where |
|---|---|
| the constants kept in static storage | `crates/dz_c/src/lower.rs`, `static_constant`, `literal_tree` |
| a constant used | `crates/dz_c/src/lower.rs`, the `ExprKind::Const` arm of `expr` |
| what `&` holds, and why constant arrays are left out | `crates/dz_flow/src/ties/held.rs`, `made` |
