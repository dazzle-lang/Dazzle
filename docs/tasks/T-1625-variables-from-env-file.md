---
id: T-1625
title: Variables from a .env file
milestone: none
status: done
kind: feature
area: std
filed: 2027-01-01
---

**The owner asked for it, 2026-12-31**, and it was done 2027-01-01 (r558, spec §14.4, `tests/run/env_file`): `Process::load_env(&Path(".env")) or return`.

The rules are those most readers of such files share. Where they differ: `$NAME` is left as it is, as nobody asked for it to be replaced; a `#` needs a blank before it to start a comment, as in Docker's and Python's, so a link keeps its `#part`; and a
mistake anywhere means nothing is set, rather than half.

On Windows an empty value is there for `Process::env` and for programs this one starts, and not for a C library's `getenv`, whose system has no such thing.

## Where the code is

| What | Where |
|---|---|
| Reading the file | `crates/dz_project/src/std/io/env_file.dz` |
| `Process::load_env` | `crates/dz_project/src/std/io/process.dz` |
| Setting one, and the lock around the environment | `dz_native_process_set_env` in `crates/dz_c/src/runtime/files.c` |
