---
id: T-1623
title: A pattern over a pack cannot call a method that kills
milestone: none
status: open
kind: bug
area: ownership
filed: 2027-01-01
---

Found while building T-1620; 0.6 has it. With a trait whose method may end views, `fn grow(&mut self) -> i32 kills self`, a pattern that calls it on each part is refused in any function:

```dz
fn all<..A: Grow>(mut p: (..A)) -> i32 {
    return total(..p.grow())        // DZ0415: `all` kills `p`, and its `kills` clause does not say so
}
```

`p` is the function's own, so there is nothing to say, and the clause it asks for, `kills p`, is refused in its turn. With a method that kills nothing it is accepted.
The part's local in the pattern is taken for a parameter of that name.

## Where the code is

| What | Where |
|---|---|
| A pattern in the reference check, and the part's local | `crates/dz_flow/src/ties/body/exprs.rs`, `ExprKind::Expand` |
| The locals of a pattern's parts | `crates/dz_check/src/check/packs.rs`, `bind_elements` |
