---
id: T-1535
title: Hash text eight bytes at a time
milestone: M12
status: done
kind: feature
area: runtime
filed: 2026-12-28
---

`str::hash` was FNV-1a, a multiplication for each byte. It is now one for each eight, the two halves of its 128-bit product laid over each
other, and SplitMix64's end as before, which takes the last eight by itself. The compiler's own 128-bit multiplication does it where there is
one (clang, GCC, MSVC on x64) and four of 32 bits elsewhere; clang, GCC and TCC give the same hashes.

Measured apart from a program, clang -O2, each hash waiting for the one before:

| Bytes | Before | After |
|---|---|---|
| 1 | 5.2 ns | 6.4 ns |
| 4 | 8.3 ns | 4.8 ns |
| 8 | 11.4 ns | 4.6 ns |
| 18 | 19.9 ns | 7.1 ns |
| 40 | 38.2 ns | 10.0 ns |
| 90 | 80.4 ns | 18.7 ns |

**A first form was wrong**, and was never pushed: it multiplied without the upper half, so a change in the last byte of an eight reached
only two bytes of the hash, and one twelve bytes on could undo it. Of a million texts of 20 bytes that differ in six digits, some sets had 22,000 pairs
with one hash. The one here has none in 348 sets of a million, of 6 to 34 bytes, and its fullest buckets are within 0.5% of chance, as FNV-1a's are.

A `HashMap` with text for its keys gives them in another order than before, which was never promised.

## Where the code is

| What | Where |
|---|---|
| The hash | `dz_hash_str`, `crates/dz_c/src/runtime/dz_rt.h` |
| The test | `tests/run/text_hashes`, which the first form fails |
