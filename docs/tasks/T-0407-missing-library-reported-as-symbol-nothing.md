---
id: T-0407
title: A missing library is reported as a symbol nothing defines
milestone: M7b
status: done
kind: bug
area: tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 9 of its report.

**What it is.** The linker said `ld: cannot find -lSDL2-static`: a library file was missing.
`dz` said "the linker could not find something the program calls", with help about a
single-header library's `*_IMPLEMENTATION` define, which had nothing to do with it.

**Why it matters.** The help sends the reader to the wrong place. A missing library file is
a different mistake from a missing definition: a wrong `link_libs` name, a library not
built, a Debug postfix ([T-0408](T-0408-pkg-config-file-l-that-names.md)), a missing
`lib_dirs`.

**Why it is this way.** `linker_failure` in `crates/dz/src/build.rs` counts any output with
`ld returned` or `linker command failed` as an unresolved symbol, and both end every failed
GNU link.

**What it would take.** Compiler work only. Recognise a missing library first:
`cannot find -l<name>` (GNU ld, lld), `library not found for -l<name>` (Apple ld),
`LNK1181: cannot open input file '<name>.lib'` (MSVC, lld-link). Say which library, which
recipe asked for it if one did (its `link_libs`, or its install's pkg-config file), and the
folders searched. Unit tests over each linker's text, as `linker_failure` would have.

**Done (2026-12-06).** `build::missing_library` finds the library a failed link could not
find, in GNU ld's, lld's, mold's, Apple ld's (both spellings), `link.exe`'s and lld-link's
words,
before the link is counted an unresolved symbol. `link_failed` then says "the linker could not
find the library `SDL2-static`", which recipe asks for it (a CMake recipe's install or
`link_libs`, a source recipe's `link_libs`, or `[cpp] link_libs`), the `lib_dirs` searched,
and any file of nearly that name there, which is how a Debug postfix shows (T-0408). An
optimised build no longer tries the link again without LTO for a missing library. Unit test
`a_missing_library_is_named_in_every_linkers_words` in `crates/dz/src/build.rs`.

## Where the code is

| What | Where |
|---|---|
| The classifier | `linker_failure`, `missing_library`, `crates/dz/src/build.rs` |
| The message | `link_failed`, `missing_library`, `crates/dz/src/cbuild.rs` |
