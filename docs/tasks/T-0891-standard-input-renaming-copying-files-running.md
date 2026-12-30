---
id: T-0891
title: Running another program, in `std`
milestone: M12
status: open
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 8.

**Missing basics in `std`:** reading standard input, renaming and copying files, running another program. I found no task for them.

Built 2026-12-28 (r520): `File::copy` and `File::rename`, on Windows, Linux, macOS and the web. `tests/run/files_renamed_and_copied`.

Reading standard input is T-1590, built 2026-12-30.

Left, a choice of the owner's:

- Running another program. A value of `Process`, the type there is, rather than a new type (D-0283): `Process("git").arg("status")`, with `run() !-> i32`, which waits and gives the exit code, and `output() !-> Output`,
  which also holds what it printed. Its arguments are given one by one, never as a line a shell reads. The names after `Process("git")` are the owner's to see before it is built.

## Where the code is

| What | Where |
|---|---|
| `File` and its natives | `crates/dz_project/src/std/io/file.dz`, `native.dz` |
| What they run | `crates/dz_c/src/runtime/files.c`, their prototypes in `crates/dz_c/src/runtime.rs` |
| What the browser keeps | `crates/dz/src/web_saves.js` |
