---
id: T-1568
title: A mark needed only by what an `#if` leaves out is an error in the other build
milestone: M12
status: done
kind: bug
area: threads
filed: 2026-12-29
---

Reported from a real project, 2026-12-29: a function that registers something in a debug build alone, `#[main_thread] fn register_tools() { #if DEBUG { … } }`, could not be written. A release build said that nothing in it needs the main thread
(DZ0593), a debug build that it does (DZ0592), and an attribute cannot be under the flag itself. The owner chose, the same day, that DZ0593 is not said of a function with a part left out by `#if`. A `lends` clause had the same fault (DZ0426), and has the
same answer. `main` and a test are on the main thread in every build, so a mark on one is still an error.

`tests/run/main_thread_under_if`, `tests/errors/main_thread_on_main_with_a_part_left_out.dz`.

## Where the code is

| What | Where |
|---|---|
| A function told that a part of it is left out | `Stripper::fn_decl`, `crates/dz_driver/src/cfg.rs`; `FnDecl::part_left_out`, `FnSig::part_left_out` |
| The two checks | `settle_main_thread`, `crates/dz_check/src/check/main_thread.rs`; `crates/dz_flow/src/steps/ties/together.rs` |
