---
id: T-1265
title: A decimal between two of the least doubles is read as 2^-1022 with MinGW's gcc
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-25
---

Found by `tools/fuzz_std.py` (T-1260). `parse_f64` of the 750 digits that are 3·2^-1075, exactly between the two least doubles, gave
`0xffffffffffffc`, 2.2e-308, in place of 1e-323. MinGW's `strtod` answers 2^-1022 there. T-0978 holds what `strtod` says to the
text and steps to the double beside it, four steps at most, since every `strtod` it knew was one off.

**Done** (2026-12-25). When the four steps do not settle it, the double is found among all of them, by halves, each held to the text:
sixty-three comparisons in place of two, and only for a `strtod` that far off.

The same digits with a 1 after them are 1e-323 too, and musl's `strtod`, which a build for the web has, gave 5e-324. The check is made with every
C library now but glibc and Apple's, for decimals longer than 19 digits.

Test: two of `tests/run/parse_numbers`.

## Where the code is

| What | Where |
|---|---|
| the nearest double to a decimal | `dz_nearest_double`, `dz_nearest_at_most` in `crates/dz_c/src/runtime/files.c` |
| which decimals are asked | `dz_strtod_may_miss` there |
