---
id: T-0891
title: Running another program, in `std`
milestone: M12
status: done
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 8.

**Missing basics in `std`:** reading standard input, renaming and copying files, running another program. I found no task for them.

Built 2026-12-28 (r520): `File::copy` and `File::rename`, on Windows, Linux, macOS and the web. `tests/run/files_renamed_and_copied`.

Reading standard input is T-1590, built 2026-12-30.

Running another program, built 2027-01-01 (r554), by the names the owner agreed: `Process("git").arg("status").run()`, and `.output()`, which also gives what it printed.

- `output` gives a `ProcessOutput`, not an `Output`, which is what `Add` and the other operators' traits call theirs.
- What it writes to the error stream is shown, as `$(…)` in a shell does, so a failure is not silent.
- Windows hands a program one line, not a list, so the line is written as its start splits it again. `CreateProcessW` also looks in the program's own folder and the current one before the system's, and gives a `.cmd` to `cmd`, which reads quotes its own way. So the file is looked for here, and a script is refused.
- The program started has the three streams and no other handle or file: on Windows by a list of handles, on macOS by `POSIX_SPAWN_CLOEXEC_DEFAULT`, on Linux because `File` opens with `O_CLOEXEC`. A file a C library opened stays open in it on Linux.

Checked on Windows by Cranelift, clang, gcc and TCC; on Linux (glibc, x86-64), built by `zig cc` and run in WSL, with 200 programs started by all threads at once; on the web under Node. For macOS it was compiled only.

Not built, as nobody asked: another current folder or environment for it, giving it its input, its output as bytes, one that runs on beside this program.

## Where the code is

| What | Where |
|---|---|
| `File` and its natives | `crates/dz_project/src/std/io/file.dz`, `native.dz` |
| What they run | `crates/dz_c/src/runtime/files.c`, their prototypes in `crates/dz_c/src/runtime.rs` |
| Running a program | `crates/dz_project/src/std/io/process.dz`, `crates/dz_c/src/runtime/process.c` |
| What the browser keeps | `crates/dz/src/web_saves.js` |
