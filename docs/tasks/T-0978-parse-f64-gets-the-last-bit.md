---
id: T-0978
title: `parse_f64` gets the last bit wrong on some exact ties
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B22: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). `parse_f64` gives the nearest `f64` on Windows for every length of text, and a tie
goes to the even one. The Universal CRT's `strtod`, clang's and cl's, takes some exact ties to the odd one:
27 of 6000 drawn at random, 9130 of 120000 drawn between 2^41 and 2^53, every one of 22 digits or
more. TCC's build already held its answer against the exact middle; every Windows build now does for a number of
more than 19 digits. A shorter one is as fast as it was.

A number too small for an `f64` keeps its sign with TCC, `-0`, as with the others.

MinGW's `strtod` reads 28 of 1000 ties between two of the smallest numbers there are, below 2.2e-308 and
over 700 digits long, as 2.2e-308. That is left.

## Where the code is

| What | Where |
|---|---|
| text to a float | `crates/dz_c/src/runtime.rs`, `dz_native_text_parse_f64`, `dz_nearest_double`, `dz_strtod_may_miss` |
| tests | `tests/run/parse_numbers` |
