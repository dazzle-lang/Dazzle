---
id: T-0852
title: A compiler upgraded in place keeps the old compiler's objects
milestone: none
status: done
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-68](../audit-2026-12-22.md#aud-68): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 554

**Done** (2026-12-23). The compiler's file, with its size and time (`fresh::tool_line`), is in the
key of the program's own objects and of the `no-lto` marker (`crates/dz/src/cbuild.rs`), of a
library's objects, and of a CMake tree's setup, both compilers' (`crates/dz/src/native.rs`), as it was
already in that of the shared `std`, the wrappers and the DLLs. Held by
`an_upgraded_compiler_compiles_everything_again` (`crates/dz/tests/stamp.rs`).

Every library is built once more by the first build after this one, the CMake ones too. On macOS
`/usr/bin/cc` is a shim whose file an Xcode upgrade need not change, so a new Xcode may still go
unseen there.
