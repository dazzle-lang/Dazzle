---
id: T-1281
title: What a `&str` from `str::from_utf8` is once the bytes under it are changed
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-25
---

`str::from_utf8(a)` checks the bytes once and gives a view of them, and safe code may write `a` after: a write to an element
kills no view of an array (§6.7). So a `&str` may hold bytes that are no text. Asked: can safe code then read past its
end, or be given a `char` that is none?

**No**, so nothing was built but a test. Three things hold it:

- The length is the text's own and the array's memory stays where it is while the view lives: what moves or ends it kills the
  view (`DZ0413`).
- Every read of a character goes through `decode_utf8`, which asks how many bytes are left before it reads each, and gives
  `U+FFFD`, one byte wide, for a sequence that is cut short, too long, a surrogate or past `U+10FFFF`. It is what `bytes as
  &str` in `unsafe` relied on already.
- Everything else in `std` that takes a `&str` treats it as bytes with a length, and the C it hands one to does too: the
  numbers' parsers, `HashMap`'s keys, files, and Windows' conversion to UTF-16.

Tried with 3000 arrays of up to 23 bytes, written with what breaks UTF-8 most while the text was alive, through every method that
reads or cuts a `&str`, `String` and `String32`, and formats: with AddressSanitizer, without regions, and in release.
Two `parallel` calls, one reading the text and one writing the bytes, are refused (`DZ0424`).

**What such a text can do is panic**, in the operations that take a byte position and hold it to be where a character
starts: `insert_at`, `truncate`, and right-aligned padding, `{:>12}`, which puts the blanks in before the text. A panic is
no hole. Left as it is.

## Where the code is

| What | Where |
|---|---|
| Reading a character | `crates/dz_project/src/std/text/chars.dz`, `decode_utf8` |
| Test | `tests/run/text_over_bytes_that_change` |
