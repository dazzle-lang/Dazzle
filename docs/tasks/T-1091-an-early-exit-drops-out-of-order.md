---
id: T-1091
title: A `return` in a branch drops what the branch looks into before the branch's own locals
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found with T-1090. A `return`, a `break`, a `continue` or a failure passed on dropped every temporary of the
statements around it first, then the scopes, innermost first. The end of a block drops the block's locals
first, then the temporaries. So in

```dazzle
if let &x = maybe("a value") {
    let _e = eye(x)
    return
}
```

`x`'s value was dropped before `_e`, whose `drop` reads it: **memory already freed, read in safe code**. The
checker allows it because in the order §6.5 gives it is right. Without a view, only the order of two `drop`s
that print was wrong.

Each scope now knows how many temporaries were there when it opened. An exit goes from the innermost scope
out: the temporaries made inside it, its locals, and so on. That is the order in which they were made, turned
round. The C of the bench programs is the same to the byte.

## Where the code is

| What | Where |
|---|---|
| What an exit drops, in order | `drop_on_exit` in `crates/dz_c/src/lower/scopes.rs` |
| How many temporaries were there when a scope opened | `Scope::temps` in `crates/dz_c/src/lower.rs`, set by `open_scope` |
| The test | `tests/run/exits_drop_in_order` |
