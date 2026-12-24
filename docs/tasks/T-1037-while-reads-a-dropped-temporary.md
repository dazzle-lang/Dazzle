---
id: T-1037
title: `while next(n) != none` reads the value after it is dropped
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found while testing T-1033, on master too. The loop ends after one pass, with every compiler:

```dz
while next(n) != none {      // `next` gives a `T?` whose `T` has a `drop`
    n += 1
}
```

A `while`'s condition is worked out, then the values it made are dropped, then the loop asks whether to
go on. The condition was put in a local before the drops, except where it was "simple", and a field of a
local, `t.has` or `t.left`, is simple: it was read after the drop had cleared the value.

**Fixed** (2026-12-24): only a name or a literal is left as it is.

Test: `tests/run/while_reads_a_temporary`, the condition on a `T?`, on a field and beside `||`, and the
same reads in a `let`, a `return`, a block and an `if`, which were right.

## Where the code is

| What | Where |
|---|---|
| a `while`'s condition and what it drops | `crates/dz_c/src/lower.rs`, `StmtKind::While` in `stmt` |
