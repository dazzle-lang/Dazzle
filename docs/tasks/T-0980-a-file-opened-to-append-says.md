---
id: T-0980
title: A `File` opened to append says 0, and listing a file says Other
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B24 and B25: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A file opened to append is at its end, and `position()` says so. Listing a file is
`IoError::NotFound` on Windows too, as on Linux and macOS, whose `ENOTDIR` already was: no directory
is at the path.

## Where the code is

| What | Where |
|---|---|
| opening a file | `crates/dz_c/src/runtime.rs`, `dz_native_file_open`, both systems' |
| the system's errors as `IoError`'s | the same file, `dz_io_failed_windows` |
| tests | `tests/run/files`, `disk` |
