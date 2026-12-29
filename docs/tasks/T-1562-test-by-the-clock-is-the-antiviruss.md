---
id: T-1562
title: A test that says "it hung" by the clock fails when the machine keeps programs waiting
milestone: M12
status: done
kind: bug
area: testing
filed: 2026-12-29
---

`a_panic_ends_the_program_whatever_its_function_does` said "it hung" for the third time in a whole Windows suite (T-1521, T-1544): three runs in a row, each over 30 s, though every one of them ended. The
same program, run 240 times with 12 at once, took 3.0 s at most and never stuck, and the test passed twice of twice alone.

A program that hangs never ends, so the clock was asking about the machine. Both tests of the file with a limit now wait for the program up to five minutes, and fail only when it has not ended by then.

`ends`, `crates/dz/tests/log.rs`.
