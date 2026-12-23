---
id: T-0866
title: Parsing numbers gives a wrong last digit, or `inf`
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-56](../audit-2026-12-22.md#aud-56): **low**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Done (2026-12-23)

- **`f32`**: `dz_native_text_parse_f32` takes the nearest `f64` and rounds it, and where that `f64` is exactly
  halfway between two `f32`s, asks the text which side it was on (`dz_decimal_compare`). Not `strtof`,
  which under the bundled TCC is `(float)strtod` (`tools/tcc/dzcompat.c`).
- **`none` past what the type holds**, `"1e400"`, and `"3.5e38"` for an `f32`.
- **The locale**: the text is given to `strtod` with the point its locale writes, which `snprintf` tells, and
  what `{:.2}` writes has its point put back.
- Found with it: under the bundled TCC on Windows, `msvcrt.dll`'s `strtod` reads 17 digits and drops the rest, so
  a long `f64` could be the next one. `dz_nearest_double` holds the text against the exact middles there.

Test: `tests/run/parse_numbers`, whose bits were worked out with exact fractions, run in C's locale and in
Germany's, with clang, gcc, `cl.exe` and TCC on Windows. In `crates/dz_c/src/runtime.rs`.
