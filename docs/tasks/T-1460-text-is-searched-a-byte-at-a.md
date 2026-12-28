---
id: T-1460
title: Text is searched, cased and walked a byte at a time
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

Measured beside Rust, the same work in each: Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

| | before | after | Rust |
|---|---|---|---|
| 20 searches of a 150 KB text for a word | 3.14 ms | 0.28 | 1.12 |
| and for one character | 0.84 | 0.08 | 0.14 |
| `lines()` | 1.01 | 0.20 | 0.21 |
| `split(",")` | 2.49 | 1.58 | 2.67 |
| `replace` | 0.78 | 0.05 | 0.53 |
| `to_ascii_uppercase` | 9.97 | 0.08 | 0.05 |
| `chars()` over ASCII | 10.47 | 5.84 | 6.04 |

- A search is the runtime's `text_find`: the first and last byte of what is looked for, 32 places at once in a loop that C compilers do with vectors, and for one byte the
  first 32 eight at a time in a register, since the next comma is most often near, then `memchr`.
- The ASCII cases copy the text and flip a bit of each letter in place, with no branch; they decoded and encoded every character.
- `Chars` steps over an ASCII character where the loop is, with no call.

## Where the code is

| What | Where |
|---|---|
| the search | `crates/dz_c/src/runtime/natives.c`: `dz_native_text_find`; `std/text/text.dz`: `find_bytes` |
| the cases | `std/text/text.dz`: `ascii_case` |
| the walk | `std/text/chars.dz`: `get`, `advance` |
| the test | `tests/run/text_search` |
