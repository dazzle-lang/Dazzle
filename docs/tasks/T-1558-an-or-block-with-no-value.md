---
id: T-1558
title: An or block that gives no value was taken for one that leaves
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-29
---

Found 2026-12-29 beside a report that `Process::exit(1)` does not end a function that promises a value.

`let v = find(0) or { log() }` passed the check, and `v` was whatever its memory held: a number, or a `String` that is dropped later. A block with no value was taken for one that never ends, though §9.4 asks for a value or a way out. It is held
to that now, `DZ0523`, as the arms of an `if` were (r532). A statement, `f() or { log() }`, needs no value.

`or { Process::exit(1) }` was accepted only by that mistake, so the compiler knows now that `Process::exit` never comes back, as §14.4 says: it may stand where a value is needed, and end a function that promises one. A block that ends in a
`loop` nothing breaks out of was refused as the arm of an `if`, and is no longer.

**Left, the owner's call:** a way to say the same of a function of one's own.

## Where the code is

| What | Where |
|---|---|
| What the clause gives | `or_clause`, `crates/dz_check/src/check/or_clause.rs` |
| `Process::exit` | `ends_the_program`, `crates/dz_check/src/check/exprs.rs`; `walk_call`, `crates/dz_flow/src/lib.rs` |
| A block that ends in a `loop` | `block_valued`, `crates/dz_check/src/check/stmts.rs` |
| The tests | `tests/errors/or_block_with_no_value.dz`, `tests/run/never_comes_back` |
