---
id: T-0947
title: A simple local passed before an argument with `or` or `if` is read again after it
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A6: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): A simple local before an argument that is lifted into statements (`or`, `if`, `switch`, a block)
is held when those statements may write it. With T-0946.

`tests/run/arguments_complete`.

## Where the code is

| What | Where |
|---|---|
| the lifted arguments | `crates/dz_c/src/lower.rs`, `args_as_listed` |
