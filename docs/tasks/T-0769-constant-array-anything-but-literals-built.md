---
id: T-0769
title: A constant array of anything but literals is built at each use, and a slice of it outlives it
milestone: M3
status: done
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
| which values have storage, and which are temporaries | `crates/dz_check/src/storage.rs`: `constant_object`, `temporary_root`, `arrays_viewed` |
| a temporary's local, and where it dies | `crates/dz_flow/src/ties/held.rs`; `Analysis::temporary` in `ties/body.rs` |
| `DZ0407` for what a method of a temporary lends | `crates/dz_flow/src/lib.rs`, `viewed_temporary` |
| a constant's initialiser in the C | `crates/dz_c/src/lower.rs`, `constant_text`, `initializer` |
| a constant built before `main` | `crates/dz_c/src/glue.rs`, `built_once`, `build_constants` |
| what the C holds to the end of the block | `crates/dz_c/src/lower.rs`, `hold_root`, `held_constant` |

## Done (r308, 2026-12-21)

A constant array built from constants alone is one object: written as a C initialiser where C
can, and otherwise filled in before `main` (`[2]i32?`, an array of tuples). One that calls a
function, or has a drop, stays a value made at each use, and the checks now know it for a
temporary. Which is which is one function, read by the checks and by the C.

Trying it turned up four more holes, all of them safe code reading memory that was gone, and
fixed here since they are the same question of what a slice points into:

- `s = xs`, an array assigned to a slice with no `&`, was not followed at all, for a plain
  local as well. It was the widest of them.
- `&make().x`, `&make()[1]` and `make()[0..2]` pointed into a temporary no check followed. The
  C now holds the whole temporary to the end of the block, and the checks end it there.
- `&names()[0]`, for a list `names()` makes, read a list already dropped. It is DZ0407.
- `const BOTH: [2]i32? = [1, 2]` printed the wrong values: its C initialiser left out the
  flags of the optionals.

`s = Table::ROWS`, a constant declared in a type, was refused as a temporary, and is accepted.

Left open: a constant that is itself a slice, T-0771.
