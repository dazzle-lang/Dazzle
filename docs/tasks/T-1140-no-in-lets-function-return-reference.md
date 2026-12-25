---
id: T-1140
title: No in lets a function return a reference to a view it was given
milestone: M22
status: open
kind: bug
area: checker
filed: 2026-12-24
---

Found while testing T-1136. No spelling is accepted:

```dz
fn same(p: &mut &[]i32) -> &mut &[]i32 in p {
    return p
}
```

is `DZ0414`, "this may point anywhere under `p`, into what it owns", and its help says to write `in p@*`, which gives the same error with the same help. It was so before T-1136 too. A `&mut List<i32>` handed on the same way is accepted.

It refuses valid code and is not unsound. The way round is to write what the function would have done with the reference in place of the call.

## Where the code is

| What | Where |
|---|---|
| the message | `invalid_returns` in `crates/dz_flow/src/ties/report.rs` |
| what makes one | the return check in `crates/dz_flow/src/ties/body.rs` |
