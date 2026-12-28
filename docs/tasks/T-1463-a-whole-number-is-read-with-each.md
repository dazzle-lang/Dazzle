---
id: T-1463
title: A whole number is read with each digit checked
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

`parse_i64` and `parse_u64` multiplied and added with a check at each digit. 18 digits always fit an `i64` and 19 a `u64`, so only a longer text is read so now.

A CSV of 50,000 lines of four fields, split and read, with T-1460 and T-1464: 2.97 ms before, 1.98 after, 2.15 in Rust. Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

## Where the code is

| What | Where |
|---|---|
| the reading | `std/text/text.dz`: `parse_i64`, `parse_u64` |
| the test | `tests/run/whole_numbers_read` |
