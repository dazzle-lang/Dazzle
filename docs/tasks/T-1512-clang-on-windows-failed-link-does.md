---
id: T-1512
title: clang on Windows: a failed link does not say what is missing
milestone: M12
status: done
kind: bug
area: dz
filed: 2026-12-28
---

**What was wrong.** Visual Studio's clang links a debug build with `link.exe`, which writes its errors to standard output, and `dz` showed only what the driver wrote to the other: "linker command failed with exit code 1104".
A library that is not there was never named, and neither was a function nothing defines, and the help was the one for a definition missing whichever it was. Found by the test of `link_libs` that T-0882 asked for.

**What it does now.** What the linker wrote is read from both. A missing library is named, with who asked for it, for `LNK1104` too, which is what `link.exe` says instead of `LNK1181` where it was given a folder to look in.

**Held by** `a_library_built_already_is_linked_by_name` in `crates/dz/tests/library.rs`, which failed with `DZ_CC=clang` on Windows.

## Where the code is

| What | Where |
|---|---|
| Why a link failed | `link_failed` in `crates/dz/src/cbuild.rs` |
| The library a linker names | `missing_library` in `crates/dz/src/build.rs` |
