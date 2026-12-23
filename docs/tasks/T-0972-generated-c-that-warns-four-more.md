---
id: T-0972
title: Generated C that warns: four more shapes
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A19: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): GCC's `-Wtype-limits` and `-Wmissing-braces` and MSVC's C4310 are off for the generated C, as they are about correct
programs, and a number an `f32` cannot hold is written as the 0 or the infinity it becomes. clang's
`-Winfinite-recursion` was already off in `dz`'s own builds; it showed only in the audit's own.

`tests/run/quiet_c`.

## Where the code is

| What | Where |
|---|---|
| the flags | `crates/dz/src/cbuild.rs`, the flags and `MSVC_QUIET` |
| a float's text | `crates/dz_c/src/lower.rs`, `float_literal` |
