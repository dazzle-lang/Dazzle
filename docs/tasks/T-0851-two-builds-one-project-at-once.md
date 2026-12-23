---
id: T-0851
title: Two builds of one project at once, or an edit during a build, can go wrong
milestone: none
status: done
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-67](../audit-2026-12-22.md#aud-67): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/tests/run.rs`, about line 3837
- `crates/dz_cppimport/src/disk.rs`, about line 105

**Done** (2026-12-23). `build/c` is one `dz`'s at a time (`TreeLock::of_build`,
`crates/dz/src/native.rs`), from asking whether the last build still holds until the program is
there; `dz run` lets go before the program runs. `dz test`, `dz bench`, `dz c` and `dz fetch` take
it too. The lock is the system's, on `obj/building.lock`, so it goes with a process that is stopped:
the one CMake trees had was a file kept fresh by a thread, which held the next build for 20 s after
a Ctrl+C, and they use this one now.

An input edited after the compile that read it began leaves no stamp (`stamp_lines`), nor an entry
in the header cache (`crates/dz_cppimport/src/clang.rs`, `import`), and a header edited between its
import and the end of the build makes the next one run (`fresh.rs`, `try_write`). A time still to
come is not taken for an edit.

Held by `two_builds_at_once_take_turns`, which failed on Windows with a program "used by another
process", `a_library_edited_while_it_is_compiled_is_compiled_again` and
`a_header_edited_after_it_is_read_is_read_again` (`crates/dz/tests/stamp.rs`); each fails without
its fix. The tests that build one project in a scratch folder of their own keep doing so: they test
different things and would only wait.
