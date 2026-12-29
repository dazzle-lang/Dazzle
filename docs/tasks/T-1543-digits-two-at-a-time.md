---
id: T-1543
title: Digits are written two at a time
milestone: M12
status: done
kind: feature
area: backend
filed: 2026-12-29
---

A number's digits were divided off one at a time, and a float's then copied one at a time to each side of its point. They are taken two at a time now, eight zeros at the end
of a short float's are not written at all, and the copies are of a fixed length, which is a few moves.

A float between 0 and 1 with eight decimals took 33.9 ns and takes 21.7 (clang), 35.4 and 23.1 (GCC). The text is the same as before for 48 million numbers: random bits, decimals of
two to eight places, whole numbers, `f32`s and powers of two.

## Where the code is

| What | Where |
|---|---|
| Floats | `dz_integer_digits` in `crates/dz_c/src/runtime/digits.c`, `dz_shortest_fixed` in `natives.c` |
| Integers | `write_digits` in `std/core/format.dz` |
| The test | `digits` and `floats` in `tests/run/filled_in_blocks` |
