---
id: T-1521
title: A test times the antivirus looking at the program it just built
milestone: M12
status: done
kind: bug
area: testing
filed: 2026-12-28
---

**What was wrong.** `a_panic_ends_the_program_whatever_its_function_does` said "it hung" in some runs of the whole suite on
Windows, on either of its two programs, and never alone. It timed `dz run` against 30 s, and with it the first start of a
program no one had seen. Of 40 copies of a program that panics, each of a new name and started once, at least six built by GCC took
10.0 to 10.9 s, where the same one started 3,000 times took 0.02 s, 0.3 s at most. That is Windows' antivirus looking at an unknown program, as far
as can be told from outside: which of a run's 30 s were its is not known, as the failure was not caught in the act.

**What was done.** Each of the two tests with a limit runs its program once first, and times the second run. The limits are as they were.

`crates/dz/tests/log.rs`.
