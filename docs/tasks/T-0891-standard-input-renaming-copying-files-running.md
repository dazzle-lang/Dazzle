---
id: T-0891
title: Standard input, renaming and copying files, and running another program, in `std`
milestone: M12
status: open
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 8.

**Missing basics in `std`:** reading standard input, renaming and copying files, running another program. I found no task for them.

Built 2026-12-28 (r520): `File::copy` and `File::rename`, on Windows, Linux, macOS and the web. `tests/run/files_renamed_and_copied`.

Left, each a choice of the owner's:

- Reading standard input. Recommended: a type `Input`, as `File` is one, with `Input::line() -> String?` (`none` at the end), `Input::text() !-> String` for all of it and `Input::bytes()`.
- Running another program. Recommended: a type `Command`, `Command("git").arg("status")`, with `run() !-> i32`, which waits and gives the exit code, and `output() !-> Output`, which also
  holds what it printed. Its arguments are given one by one, never as a line a shell reads.

## Where the code is

| What | Where |
|---|---|
| `File` and its natives | `crates/dz_project/src/std/io/file.dz`, `native.dz` |
| What they run | `crates/dz_c/src/runtime/files.c`, their prototypes in `crates/dz_c/src/runtime.rs` |
| What the browser keeps | `crates/dz/src/web_saves.js` |
