---
id: T-1607
title: On Windows what a program printed is lost when a thread ends as main returns
milestone: M12
status: done
kind: bug
area: std
filed: 2026-12-31
---

**What was wrong.** On Windows, a program that returned from `main` just as threads of it ended now and then printed nothing at all, though it ended with its code: 11 runs in 413 of one with sixteen such threads, a release build by
GCC (MinGW). What `println!` writes to a pipe or a file is held until the program ends, and the process was ended before the C library wrote it out. `Process::exit` wrote it out first, and `main` returning did not.
Older than 0.6. `tests/run/exit_on_many_threads` failed on it once in a whole suite, and 4 times in 12,821 runs by itself.

**What it does now.** What was printed is written out before anything of the end is begun, whichever way the program ends: none lost in 420 runs of the first program, nor in 12,839 of the second.

**Held by** `a_program_ends_with_its_code_beside_threads_that_run_on`, which runs such a program two hundred times.

## Where the code is

| What | Where |
|---|---|
| `dz_end_first` | `crates/dz_c/src/runtime/files.c` |
