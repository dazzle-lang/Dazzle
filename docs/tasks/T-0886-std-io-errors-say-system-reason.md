---
id: T-0886
title: `std/io`'s errors say the system's reason
milestone: M12
status: done
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 3.

**Error messages that say why.** `cannot open /etc/hostname` was "too many open files". Add the system's reason to `e.message` in `std/io`.

**Done 2026-12-28 (r516).** `io_last_reason` in `crates/dz_c/src/runtime/files.c` has the words, our own rather than
`strerror`'s, so a message is the same on every system; a failure with none is given by its number. On Windows a file that
another program has open, and a folder opened as a file, are told from one no one may open. `tests/run/file_errors_say_why`.
