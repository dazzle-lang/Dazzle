---
id: T-1559
title: std has no lock between two programs
milestone: M12
status: done
kind: feature
area: stdlib
filed: 2026-12-29
---

Asked for by a real project, 2026-12-29. `std` has nothing by which one program keeps another from a file or a folder they share, so it is done through a C library today. Agreed the same day, with what T-0891 leaves (standard input and running another
program), after JSON, TOML and CSV. The network is T-1567's.

**Done 2027-01-01** (r557, `tests/run/file_lock`), as the owner said it: `let lock = File::lock(&path) or return` gives a `FileLock`, let go when it is dropped and by the system when the program dies. It waits.

- Windows: `LockFileEx` of one byte far past the file's end, so the file can still be read and written by anyone, as elsewhere. Linux and macOS: `flock`, and the lock is asked for again where the file was removed or replaced while it waited. The
  web: a page is one program, so it is between its threads.
- **One that does not wait is not built.** It would be natural as `File::try_lock(&path) !-> FileLock?`, `none` while another has it (`LOCKFILE_FAIL_IMMEDIATELY`, `LOCK_NB`): a game that says "already running" wants it.
- `let lock = …` was warned about, `DZ0406`, since nothing reads it. A value with an `impl Drop` and no method and no `pub` field can only be held, so a variable of such a type is no longer said to be unused, whoever wrote the type.

Run on Windows with clang, GCC, TCC and MSVC and by Cranelift, on Linux (x86-64, built by `zig cc`, run in WSL) and on the web under Node. For macOS it was compiled, not run.

## Where the code is

| What | Where |
|---|---|
| `File::lock`, `FileLock` | `crates/dz_project/src/std/io/file.dz`, `file_lock.dz` |
| The three systems | `crates/dz_c/src/runtime/lock.c` |
| What is not said to be unused | `held_for_its_end` in `crates/dz_flow/src/unread.rs` |
