---
id: T-1513
title: A program crashes as it ends while a thread of it prints
milestone: M12
status: done
kind: bug
area: std
filed: 2026-12-28
---

**What was wrong.** On Windows, in a program built by clang or `cl`, a thread that ran on and printed as the program ended made it crash (0xC0000005) in place of ending with its code, by `main` returning as by `Process::exit`: with a
hundred threads that print, 27 runs in 100 with clang and 26 with `cl`, a release build. Microsoft's C library, linked into the program, takes its streams and their locks down first and ends the process after. GCC's (MinGW) and the
bundled TCC's, which are DLLs, did not in 100 runs each. Older than 0.6. `exit` called on two threads at once is undefined in C besides. Found by `tools/fuzz_mutate.py`, seed 90215, a `spawn` copied into a loop: a mutant
that ended with no code.

**What it does now.** The process is ended by the last thing `exit` runs, before the streams go, once they are flushed; it is registered first of all, so a C++ library's static objects are destroyed before it, as they were. And the first
thread to come decides the code, as the first to panic already does, while the others wait for the end. On the web nothing waits: a thread's `exit` is carried out by the page's own thread, which so must not wait for it.

A C library that calls `exit` itself ends as C has it: its code cannot be known where the process is ended.

**Held by** `a_program_ends_with_its_code_beside_threads_that_run_on`, which runs three programs thirty times each, and `tests/run/cpp_statics_at_the_end`.

## Where the code is

| What | Where |
|---|---|
| `dz_end_first`, `dz_end_process`, `dz_native_process_exit` | `crates/dz_c/src/runtime/files.c` |
| The end of C's `main` | `run_main` and `harness_main` in `crates/dz_c/src/lib.rs` |
| The same for a panic | `dz_abort` in `crates/dz_c/src/runtime/start.c` |
