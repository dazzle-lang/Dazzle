---
id: T-1142
title: `{:^N}` puts a value in the middle of a width
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-24
---

The user's call (2026-12-24): "If rust has it then add it too" (D-0212, spec §12.9). As Rust's, an odd
space goes after the value. The width is at most 128, for a number as well, and takes no zeros.

## Where the code is

| What | Where |
|---|---|
| the spec checked | `dz_check/src/check/format.rs`, `alignment_fits`, `SIDES`, `MOST_BEFORE` |
| the padding | `dz_project/src/std/core/formatter.dz`, `end_padded`, `write_number`, `set_spec` |
| the tests | `tests/run/format_align`, `tests/errors/format_alignment.dz` |

## Done (2026-12-25)
