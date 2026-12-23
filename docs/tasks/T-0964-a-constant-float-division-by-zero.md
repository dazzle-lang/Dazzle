---
id: T-0964
title: A constant float division by zero through casts does not build with cl
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A18: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): The zero is found through a cast and a sign, and the division goes through `dz_fdiv_*` as a plain
`0.0`'s did.

`tests/run/quiet_c`.

## Where the code is

| What | Where |
|---|---|
| the zero | `crates/dz_c/src/lower.rs`, `is_zero_literal` |
