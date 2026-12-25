---
id: T-1263
title: A failed read of a file may say what failed before it
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-25
---

`f.read(…)` of a file opened to write failed with `IoError::NotFound` when something had looked for a missing file before it, and with
`Other` when nothing had. Windows's C libraries set no `errno` for that failure, and the run-time read the last one, whoever it was of.

Beside it, one failure had two codes. A folder opened as a file, or removed as one, was `PermissionDenied` on Windows and `Other` on
Linux; and `Path("").modified()` on Linux and macOS gave whatever failed last.

**Done** (2026-12-25). `errno` starts at 0 for each call on an open file. A folder where a file should be is `PermissionDenied` everywhere, as
Windows says it, and the empty path is `NotFound`.

Tried on Windows with TCC, clang, gcc and cl, and on Linux: a read-only file opened in each mode, written, removed; a file removed, replaced
and cut short while open; a folder used as a file and a file as a folder; names with spaces, accents, Chinese, a character past the first
65,536 and a zero; a name Windows takes from nobody; seeking past the end and past what a file can hold. All else was right.

Test: `misused` in `tests/run/files`.

## Where the code is

| What | Where |
|---|---|
| `errno` cleared | `dz_as_file` in `crates/dz_c/src/runtime/files.c` |
| what each `errno` is of `IoError` | `dz_io_failed`, `dz_io_failed_windows` there |
