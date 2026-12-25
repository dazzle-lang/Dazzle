---
id: T-1215
title: What an `if let`, a `for`, a `case` or an `or` binds is never ended
milestone: M12
status: done
kind: bug
area: flow
filed: 2026-12-24
---

Found while testing closures made in blocks, 2026-12-24. `for i in 0..3 { o = &i }`, `if let x = some { o = &x }` and `case A(v) { o = &v.x }`
compiled, and `o` was read after the block: a stack slot used again, in safe code. A local of the block's own was
`DZ0413` there. The walk of ties ends a block's locals as it leaves, and these are declared outside the block they
belong to. A closure over one, `f = fn() { return i }`, was kept the same way.

**Done** (2026-12-24). Each ends with its block, on every way out of it, `break` and `continue` among them. What a binding
itself views is untouched: a `&T` or a `&str` from a loop is kept past it as before.

**Not ended**: a binding that stands for a temporary container, `for w in format!(…).split(" ")`, whose text lives as long
as the loop and may be kept from pass to pass.

## Where the code is

| What | Where |
|---|---|
| what a block is given from outside it | `crates/dz_flow/src/ties/body.rs`, `bound_in` |
| ended with the block | `crates/dz_flow/src/ties/body/stmts.rs`, `block_scope` and `unwind` |
| who says so | `ties/body/exprs.rs` (`if let`, `switch`, `or`), `ties/body/stmts.rs` (`for`) |

Tests: `tests/errors/binding_ends_with_its_block`; `tests/run/binding_viewed_in_its_block`.
