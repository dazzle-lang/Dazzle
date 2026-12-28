---
id: T-1522
title: A panic goes through Windows' crash reporter when clang or cl built the program
milestone: M12
status: open
kind: feature
area: backend
filed: 2026-12-28
---

A program built by clang or `cl` ends a panic with the Universal CRT's `abort`, which asks Windows for a crash report: the
process ends with 0xC0000409, and Windows may start its reporter, keep a report on disk and send it, as the machine's settings
say. One built by GCC or the bundled TCC ends with 3 and none of that. Six at a time, a program that panics took 0.20 s to end built by clang, 0.17 s
by `cl` and 0.02 s by GCC, the middle of some hundreds of runs each.

**To decide** (the owner's list): `_set_abort_behavior(0, _CALL_REPORTFAULT)` before a panic's `abort`, so that every compiler's
program ends the same, with 3. For it: the message and the stack are told already, a test that panics ends sooner, and an exit code should not depend on the C
compiler. Against: a game sent to others loses the crash dump Windows would have kept, and a debugger that stops at the
crash has to be thought of (`IsDebuggerPresent`).

`dz_end_panic`, `crates/dz_c/src/runtime/start.c`.
