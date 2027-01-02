---
id: T-1639
title: A constant that overflows is taken, and wraps with no word
milestone: none
status: done
kind: bug
area: checker
filed: 2027-01-01
---

**Done (r567), with T-1640.** Each is `DZ0942`, `2147483647 + 1 does not fit in `i32``, once, at the sum, and what reads the constant says nothing more. It holds in a module
for an older Dazzle too, the owner's. One that is meant to wrap says so, and `BASE.wrapping_add(1)` is a constant: an array's length, a `case`, an enum's value, what
a static starts as, and its constant takes its type from it.

```dz
const TOP: i32 = 2147483647 + 1
const N: u8 = 255 + 1

on start() {
    let a: u8 = 255 + 1
    let b = 2147483647 + 1
    let c: u8 = 200 * 2
    let d: i8 = -128 - 1
    let e: u32 = 0 - 1
    println!("{} {} {} {} {} {} {}", a, b, c, d, e, TOP, N)
}
```

It builds, and prints `0 -2147483648 144 127 4294967295 -2147483648 0`. `let a: u8 = 256` is an error (`DZ0502`), and so are these to be, each at the operator, with the two operands and the type: what is known as the program is built is no wrap anyone meant. **The owner settled it,
2027-01-01.** One that is meant says `wrapping_add`.

It is built with T-1640, where that is built, since a module for an older Dazzle is to be told the same way of both.

| What | Where |
|---|---|
| a constant's value | `crates/dz_check/src/constants.rs`, §5.1, §5.3 |
| `256` in a `u8` | `DZ0502` |
