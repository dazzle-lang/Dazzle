---
id: T-0387
title: An inclusive range ending at its type's MAX loops forever or overflows
milestone: M12
status: done
kind: bug
area: codegen
---

**Done (2026-12-05).** An inclusive range's `for` steps only while `i < b`, and its last
pass clears a flag the condition reads, `go && i <= b`, instead of stepping past `b`.
A range held in a variable, and `indexed()` over one, the same. `hazards_arith`'s
`ranges` has both loops, a range at `MAX` for every width, a held one with `continue`,
`indexed()`, an empty one and one at `i64`'s `MIN`, clean under UBSan.

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.**

```dz
fn main() {
    let top: u8 = 255
    for i in top - 2..=top { println!("{}", i) }   // never ends
    let m: i32 = 2147483647
    for j in m - 1..=m { println!("{}", j) }        // UBSan: signed integer overflow
}
```

`for i in a..=b` is lowered `for (; i <= b; i++)`, which steps past `MAX`.

**The fix.** Test before stepping: the loop runs while `i <= b`, and after the body breaks
when `i == b`, then steps; or loop over a wider unsigned count. §10.4 already means
`0..=n` to run `n + 1` passes.

## Where the code is

| What | Where |
|---|---|
| A `for` over a range lowered | `crates/dz_c/src/lower.rs`, `for_loop`: its first branch for a range written in the `for`, its `Ty::Range` arm for one held |

**Done when** both loops print three and two lines, clean under UBSan, for every integer width, in `tests/run/hazards_arith`.
