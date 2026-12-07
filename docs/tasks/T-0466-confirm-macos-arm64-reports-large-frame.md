---
id: T-0466
title: Confirm macOS arm64 reports a large frame's stack overflow as a panic
milestone: M12
status: done
kind: bug
area: codegen
---

**What is wrong.** `a_stack_overflow_is_a_panic` (`crates/dz/tests/run.rs`, T-0393) failed
on CI's macOS row (`macos-26-arm64`) the first time it ran there, run 47820763350: its
`large_frame` program, a `[16777216]u64` local, died with no output instead of printing
`panic: stack overflow`. The recursion case passed, and Linux and Windows pass all three.

**The fix made, not yet seen to work.** Commit 208dd68a. The likely cause: clang on Darwin
probes a large frame page by page (`___chkstk_darwin`) before it moves the stack pointer,
so the fault is at the guard page with the pointer still high, and the fault handler, which
judged by the pointer alone, left it to the default `SIGSEGV`. The handler now also counts
a fault address within reach of the stack's end. No Mac is at hand, so only CI can show it.

**Confirmed** (2026-12-07): run 47849134870, at 208dd68a, passed `a_stack_overflow_is_a_panic`
on the macOS row, so the fault address was the right test.

**To do.** Read the macOS job of the first CI run on `master` at or after 208dd68a (`gh run
list --branch master`, then `gh run view <id> --log-failed`). If `a_stack_overflow_is_a_panic`
passed, close this. If it failed, the assertion now prints the exit status: a signal other
than `SIGABRT` means the handler still declined, so the fault address is further from
`dz_stack_low` than `DZ_STACK_SLACK` (the estimate of the stack's end, `here - rlimit`, may
be off by what lies above `main`'s frame on Darwin); `SIGABRT` with no message means the
`write` failed.

## Where the code is

| What | Where |
|---|---|
| The fault handler and its overflow test | `crates/dz_c/src/runtime.rs`, `dz_on_fault`, `dz_guard_stack` |
| The test | `crates/dz/tests/run.rs`, `a_stack_overflow_is_a_panic` |
| The history | `docs/log/m12.md`, "A stack overflow is a panic (T-0393…)" |
