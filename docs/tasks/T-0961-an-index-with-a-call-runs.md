---
id: T-0961
title: An index with a call runs before the rest of the array literal it indexes
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A15: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): What is indexed is complete before its index runs. With T-0946.

`tests/run/arguments_complete`.

## Where the code is

| What | Where |
|---|---|
| an index | `crates/dz_c/src/lower.rs`, `index` |
