---
id: T-1464
title: A float is written by snprintf and read twice
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

- `{:.N}` was the C library's `snprintf`. Where the value is below 2^63 and no bit of it is past the 60th after the point, which is nearly every number a program shows, the
  runtime writes it with a multiply for each digit, exact and rounded half to even as before (`dz_fixed_fast`).
- Writing any float zeroed room for 336 bytes; a number of an ordinary size has 48.
- `parse_f64` and `parse_f32` looked the text over, then read it. The quick way, which takes only what the grammar does, is tried first now (`text_parse_quick`). `parse_f32` asked
  `nextafterf` for each number whether it was exactly between two `f32`s, which one bit says.

| | before | after | Rust |
|---|---|---|---|
| `format!("{:.2}", x)`, 50,000 times | 10.70 ms | 1.87 | 4.75 |
| `parse_f32`, 20,000 times | 0.88 | 0.21 | 0.20 |
| `parse_f64`, 20,000 times | 0.28 | 0.19 | 0.20 |
| 200,000 labels, `"{} hp {}/{} at {:.1}"` | 59.05 | 14.48 | 66.08 |

The first and the last have T-1448 in them too. Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

## Where the code is

| What | Where |
|---|---|
| writing | `crates/dz_c/src/runtime/natives.c`: `dz_fixed_fast`, `dz_native_format_float`; `std/core/format.dz`: `write_float` |
| reading | `crates/dz_c/src/runtime/files.c`: `dz_native_text_parse_quick`, `dz_native_text_parse_f32`; `std/text/text.dz`: `parse_f64`, `parse_f32` |
| the test | `tests/run/float_digits`, its answers worked out with exact fractions |
