---
id: T-1401
title: An element of an array behind a `^T`, and a loop over what one points at, asked for no `unsafe`
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-27
---

Found 2026-12-27 beside T-1377. §5.2 says that `[i]` through a `^T` is unsafe, and `q[0]` of a `q: ^[2]i32` was accepted anywhere: only a pointer to what is no array asked for the block. So did `for x in q`, over an array, a slice or a `List` behind a pointer. A pointer may point at what is gone, so both read freed memory
in safe code. Both are `DZ0528` outside `unsafe` now (r508).

## Where the code is

| What | Where |
|---|---|
| `q[i]` | `crates/dz_check/src/check/exprs.rs`, `ExprKind::Index`, `require_unsafe` |
| `for x in q` | `crates/dz_check/src/check/for_loop.rs`, `for_stmt` |
| The test | `tests/errors/array_behind_a_pointer.dz` |
