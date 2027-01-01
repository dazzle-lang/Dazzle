---
id: T-1622
title: A needless second error, DZ0415, where a closure reads the list its slice sorts
milestone: none
status: open
kind: bug
area: ownership
filed: 2027-01-01
---

Seen while building T-1618. `xs[..].sort_by(fn(a, b) => xs[0] < a)` is refused, rightly, with `DZ0420`: the closure reads the list the call changes. A second error comes with it, `DZ0415`, that
the function around it needs `kills xs`, which its signature already says. One mistake, one error.

## Where the code is

| What | Where |
|---|---|
| `DZ0415` | `crates/dz_flow/src/ties/body.rs`, `crates/dz_flow/src/ties/body/` |
| `DZ0420` | the same folder |
