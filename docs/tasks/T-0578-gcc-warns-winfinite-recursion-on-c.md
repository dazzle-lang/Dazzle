---
id: T-0578
title: gcc warns `-Winfinite-recursion` on the C of a recursion with no base case
milestone: none
status: open
kind: bug
area: codegen
---

Invariant 7: the generated C is warning-clean. A Dazzle function that recurses with no base
case makes gcc print `-Winfinite-recursion` during `dz run`, against the user's `.dz` line:

```dz
fn depth(n: i32) -> i32 {
    return depth(n - 1) + 1
}
```

Such a function panics with a stack overflow, which is defined (§1.1), so the warning is
noise; the C could silence it, or the checker could warn in Dazzle's own words instead.

| Where | |
|---|---|
| `crates/dz/src/cbuild.rs` | the C flags each compiler gets |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
