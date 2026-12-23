---
id: T-0946
title: A plain read after an argument's call is not ordered after it
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A5: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

clang and gcc give one value, TCC and cl another.

**Done** (2026-12-23): Every argument is now complete before a later one runs. `args_as_listed` holds in a
temporary what a later argument may write or what an earlier call reads: a plain local that is lent
or assigned somewhere in the body, and the last call too, where a plain value after it reads what it
may write. A call with nothing to interfere with is written as before, so the C of most programs is
the same. T-0947, T-0948 and T-0961 were the same fault in other places, and are the same change.

`tests/run/arguments_complete`: 40 lines, wrong on one compiler or another before.

## Where the code is

| What | Where |
|---|---|
| which arguments are held | `crates/dz_c/src/lower.rs`, `args_as_listed`, `args_before` |
| what may be written | `crates/dz_c/src/lower.rs`, `is_lent`, `reads_what_is_written` |
