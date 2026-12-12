---
id: T-0612
title: Comparing two function values passes the checker and fails in the C backend
milestone: none
status: open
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

| Where | |
|---|---|
| `crates/dz_check/src/check.rs` | where `==` takes its operands' types |
| `crates/dz_c/src/lower.rs` | where a comparison is lowered, and refused for a type it does not know |

Found on 2026-12-12, while T-0578's program was written.
