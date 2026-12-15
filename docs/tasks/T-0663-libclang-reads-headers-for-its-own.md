---
id: T-0663
title: libclang reads headers for its own default target on the host, where the C compiler's differs
milestone: M7b
status: open
kind: deferral
area: interop
---

**Split from [T-0020](T-0020-libclang-parses-with-its-own-default.md) on 2026-12-15**, whose
web half is done. Its text has the whole problem; in short: on the host, libclang reads a
header for its own default target (on Windows, MSVC's), while the C compiler that builds the
program may be another (gcc through mingw), with other C library headers: another
`wchar_t`, another `time_t`, a macro-conditional declaration that is not the one compiled.
A C++ class's layout is checked when its wrappers compile (D-0146); a C struct's is not.

**What it would take.** Since T-0020 a request has `target`, the arguments that place a parse
on a machine. For the host: the C compiler's triple (`gcc -dumpmachine`, `clang
--print-target-triple`; `cl.exe` its own), and with mingw its system include folders (`gcc
-E -v -x c NUL`), cached per compiler, given as `target`; a compiler whose triple cannot be
found said so, not read for the default silently. A cheap test: the triple given to libclang
is `DZ_CC`'s, with `DZ_CC` set by the test itself.

**Where the code is**

| What | Where |
|---|---|
| What a request is read with | `crates/dz_cppimport/src/clang.rs` (`arguments`) |
| The target's arguments | `crates/dz_project/src/lib.rs` (`Target::clang_args`) |
| The C compiler chosen | `crates/dz/src/cbuild.rs` (`c_compiler`) |
