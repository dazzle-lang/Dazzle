---
id: T-1007
title: parse_f32 and parse_f64 read back what {} writes for NaN and the infinities
milestone: none
status: done
kind: bug
area: stdlib
filed: 2026-12-24
---

GAME-08 of `docs/audit-game-2026-12-24.md`. `{}` writes `NaN`, `inf` and `-inf`, and each was read back as
nothing.

## Where the code is

| What | Where |
|---|---|
| the two functions | `crates/dz_project/src/std/text/text.dz`, `parse_f64`, `parse_f32`, `parse_float_word` |
| what `{}` writes | `crates/dz_c/src/runtime.rs`, `dz_native_format_float` |

**Done** (2026-12-24): the three words, spelled so. `nan`, `+inf` and `infinity` are still `none`. The sign and the
payload of a NaN are not written, so they are not read back; `to_bits` (T-1010) keeps them. Test:
`tests/run/float_words`.
`tests/run/text` and `tests/run/parse_numbers` had pinned `"inf"` as `none`; the first now reads it and the
second asks with `"infinity"`. A number too large, `1e400`, is still `none`.
