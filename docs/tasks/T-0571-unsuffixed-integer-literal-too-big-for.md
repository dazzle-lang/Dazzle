---
id: T-0571
title: An unsuffixed integer literal too big for `i32` is accepted and wraps
milestone: none
status: open
kind: bug
area: checker
---

Spec §2.5 says a literal that does not fit the type it is given is an error, and it is
(`DZ0502`) when the type is written. With no type written, the literal takes `i32` and wraps
silently:

```dz
fn main() {
    let d = 3000000000
    println!("{}", d)            // prints -1294967296
    let h = 0xDEAD_BEEF          // accepted
}
```

| Where | |
|---|---|
| `crates/dz_check/` | where an unsuffixed literal is given `i32` and checked for range |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
