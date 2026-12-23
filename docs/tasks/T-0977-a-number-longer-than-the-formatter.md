---
id: T-0977
title: A number longer than the formatter's buffer is cut or aligned wrong
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B20 and B21: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). `{:.N}` writes every digit asked for, and a number is right-aligned whatever its
length.

- The buffer for a float's text holds 24 digits after the point, and what asks for more is written by
  a function of its own, with room for the 1074 an `f64` may have; the rest are zeros.
- A number past the 64 bytes `Formatter` holds back is written where it goes, and what pads it is put
  before it when the argument ends and nothing followed it. To a stream, one past 512 bytes, the
  buffer, is padded at once, as if it were the whole of its argument: inside a larger value under a
  width it is the one case still not written as it is.

## Where the code is

| What | Where |
|---|---|
| more than 24 digits | `crates/dz_project/src/std/core/format.dz`, `write_long_float` |
| a long number under a width | `crates/dz_project/src/std/core/formatter.dz`, `write_long`, `pad_long` |
| tests | `tests/run/formatting`, `long_numbers` |
