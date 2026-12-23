---
id: T-0948
title: Defaults of parameters left out run before the arguments given
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A7: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): Defaults are evaluated after what is given, left to right, whatever the C compiler does. With
T-0946.

`tests/run/arguments_complete`.

## Where the code is

| What | Where |
|---|---|
| the defaults | `crates/dz_c/src/lower.rs`, `defaults_in_order`, `default_may_write` |
