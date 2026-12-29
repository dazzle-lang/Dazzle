---
id: T-1570
title: A function of a program that never returns cannot stand where a value is needed
milestone: M12
status: done
kind: feature
area: type system
filed: 2026-12-29
---

Asked for by a real project, 2026-12-29: `let f = open(path) or die("…")` needed a value after the call. The owner chose an attribute held to the body (D-0279). `Process::exit`, which the compiler knew by its name since T-1558, is one now.

`tests/run/no_return` on clang, gcc, `cl` and TCC, debug and release; `tests/errors/no_return_that_returns.dz`, `no_return_out_of_place.dz`.

Not done: a C function that its header declares `noreturn`, `exit` say, is not taken for one.

## Where the code is

| What | Where |
|---|---|
| What it goes on | `attributes` and `no_return_gives_nothing`, `crates/dz_resolve/src/walk.rs` |
| A call's type, `!` | `never_comes_back`, `crates/dz_check/src/check/exprs.rs`; `FnSig::no_return` |
| The body held to it | `held_to_no_return`, `crates/dz_flow/src/lib.rs` |
| The C | `DZ_NORETURN`, `crates/dz_c/src/lower.rs` |
