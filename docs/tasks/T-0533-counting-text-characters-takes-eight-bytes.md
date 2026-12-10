---
id: T-0533
title: Counting a text's characters takes eight bytes a step
milestone: none
status: done
done: 2026-12-10
kind: feature
area: stdlib
---

**Done (2026-12-10).** `parse_then_build` ran at 1.10x C++'s time with g++ (232 ms against
211) and 0.97x with clang. Callgrind put a third of the Dazzle half in `main`, 1.19 billion
instructions of it in `Text::len`, which counts characters by reading every byte, a branch
each: gcc compiled it byte by byte, about ten instructions a byte, where clang vectorised it.
The program's `world[i].len()` and `parts[i].len()` read every string; the C++ half's
`size()` and the Rust half's `String::len` are byte lengths.

`count_chars` (`std/text/text.dz`) counts eight bytes a step: a `memcpy` into a `u64`, as
`HashMap` loads its control groups, the continuation bytes (`10xxxxxx`) found by
`word & ~(word << 1) & 0x8080…` and summed by a multiply, then the tail a byte at a time.
`Text::len` and the formatter's count of what it wrote, for padding, both use it.

Measured the same day, 15 runs, the Dazzle half: g++ 232 to 187 ms (0.88x C++), clang 208 to
192 ms (0.88x); instructions 3.95 to 3.06 billion (C++ 3.37). Against Rust's half it is 1.06x
with clang, since Dazzle still reads the text and Rust does not: the program asks for
characters where the others ask for bytes. So it was changed to: its Dazzle half now sums
`byte_len()`, the size each string keeps, as `size()` and Rust's `len()` are.

`tests/run/text` checks the count against a byte-at-a-time one at every length to 200, built
of one- to four-byte characters.

**Where the code is**

| Piece | Where |
|---|---|
| The count | `count_chars` in `crates/dz_project/src/std/text/text.dz` |
| Its users | `Text::len` (same file); `Formatter::write_str`'s `m_written` in `std/core/formatter.dz` |
| The check | `char_counts` in `tests/run/text/src/main.dz` |
