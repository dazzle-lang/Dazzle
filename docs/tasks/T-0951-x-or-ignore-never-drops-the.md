---
id: T-0951
title: `x or ignore` never drops the value it ignores
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A8: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): What `or ignore` ignores is dropped there and then, as a call's result nobody reads is.

`tests/run/moved_never_dropped`, its last six lines.

## Where the code is

| What | Where |
|---|---|
| `or` | `crates/dz_c/src/lower.rs`, `or_expr` |
