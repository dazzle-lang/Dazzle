---
id: T-1540
title: A large value a block gives is built where it goes
milestone: M12
status: done
kind: feature
area: backend
filed: 2026-12-28
---

`let f = make()` of a large struct is a call that writes it where `f` is, `make__o(&f)`. `let f = unsafe { make() }` was not, nor
`return unsafe { make() }`, nor a call at the end of an arm: each made the struct in a local of its own and copied it, 672 bytes for a
`Formatter`, twice where both were written. GCC keeps such copies. A call that gives the value of a block, an `if`, a `switch` or an
`or` is now told the same place, and a `return` of one in a function that writes its result for its caller is told that.

## Where the code is

| What | Where |
|---|---|
| The call | `call_into`, `crates/dz_c/src/lower/into.rs` |
| The return | `return_value`, `crates/dz_c/src/lower/returns.rs` |
| The test | `Grid`, `tests/run/append_formatted` |
