---
id: T-1539
title: Numbers are formatted into the text they join
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-28
---

`out += format!("{},{}", x, y)` made a `String`, wrote the two into it and copied it to the end of `out`. Where every value is a
number, a `bool` or a `char`, they are now written into `out` itself. Each is copied first, as every value of a `format!` is evaluated
before any is written: `out += format!("{}", out.as_bytes()[0])` reads the text as it was. Any other value goes the old way: a `&str` may point into
`out`, which moves as it grows, and a type of the program may read `out` in its own `format`. So does a target with a call in it, `lock(m).text`: what the call made goes at the end of the
statement, and would have gone before the values were written.

A line of two `f64` appended 100,000 times, with T-1540, time for each line:

| | Before | After |
|---|---|---|
| clang, two `f64` and the text between | 98 ns | 77 ns |
| clang, one `i32` | 13.7 ns | 8.8 ns |
| GCC, two `f64` and the text between | 133 ns | 84 ns |
| GCC, one `i32` | 18.1 ns | 14.4 ns |

## Where the code is

| What | Where |
|---|---|
| Which are written straight in | `append_format`, `crates/dz_check/src/check/format.rs`, asked by `assign_through_trait` |
| What they are written with | `Formatter::appending`, `crates/dz_project/src/std/core/formatter.dz` |
| The test | `tests/run/append_formatted` |
