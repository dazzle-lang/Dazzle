---
id: T-1448
title: Each format! zeroes 640 bytes it does not use
milestone: M22
status: done
kind: feature
area: std
filed: 2026-12-27
---

A `Formatter` holds 512 bytes for a stream's text and 64 for a number held back, and one is made for each `format!`, which uses neither where nothing has a width: 640 bytes are zeroed each time, 6% of the instructions of the bench
suite's `frame` (T-1447), and more of its time.

Done as the third way that was thought of, for `std`'s `Formatter` alone: the two arrays are the last of its members, and the C backend zeroes only what is before them where one is made in place
(`default_except_in`). What `Formatter` reads of either it has written, by `m_used` and `m_held_len`, which are zeroed. No other type has it, and no attribute was made for it: that would be a way for a program to read
memory it never wrote.

With nothing else changed, the C edited by hand: 50,000 of `format!("{:.2}", x)` 2.43 to 1.90 ms, of `"Score: {}"` 3.10 to 2.46, of `"{}"` of a float 8.59 to 7.59, of a text 3.68 to 3.58 (Windows, clang, release, least of 7). With T-1464 the bench suite's `frame` takes 0.88 to 0.91 of its time before; no program of the suite is
worse, and none has another peak (`bench_ab`, all sixteen, 9 runs a side; the machine was busy, and the rows it marked were each run again: the marks did not come back, or the hot code was the same).

## Where the code is

| What | Where |
|---|---|
| the two arrays | `crates/dz_project/src/std/core/formatter.dz`: `m_buf`, `m_held` |
| what is zeroed | `crates/dz_c/src/glue.rs`: `default_except_in` |
| what a macro lowers to | `crates/dz_check/src/check/format.rs`: `formatter_call` |
