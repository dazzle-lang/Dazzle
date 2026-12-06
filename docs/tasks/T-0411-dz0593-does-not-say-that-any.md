---
id: T-0411
title: DZ0593 does not say that any function fits a #[main_thread] fn type
milestone: M20
status: open
kind: feature
area: llm-tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 2 of its report.

**What it is.** glad's loader takes `#[main_thread] fn(^cstr) -> #[main_thread] fn() -> void`.
The agent wrote a wrapper and marked it `#[main_thread]`, believing a function had to carry
the mark to fit that type. DZ0593 then said nothing in it needed the main thread, which read
as a contradiction. In fact §22.5 says any function fits a `#[main_thread] fn` type, and it
does: an unmarked wrapper is accepted.

**Why it matters.** An agent or a reader hits a "catch-22" that is not there, and works
around it, here by writing C.

**What it would take.** Compiler work only. When the marked function is used as a value
(passed or stored where a `#[main_thread] fn` is wanted), DZ0593's help adds that any
function fits that type, so the mark can go. Whether an unneeded mark should be a warning is
[T-0422](T-0422-unneeded-main-thread-error-not-warning.md), the user's call.

## Where the code is

| What | Where |
|---|---|
| DZ0593 | `MAIN_THREAD_UNNEEDED` in `crates/dz_check/src/check.rs` |
