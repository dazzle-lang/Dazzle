---
id: T-1187
title: A library's header prints no warnings in a build
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-10): `cl.exe` warned of a flexible array member (C4200) and of a struct packed to 2 bytes (C4121) in a
library's header, once for each file of the program, on every build. §15.1 says a library's warnings are not the project's to fix.
clang and GCC did it too, for an unused parameter or a signed comparison in a `static inline` function.

## Where the code is

| What | Where |
|---|---|
| the headers each file of the program includes | `crates/dz_c/src/pieces.rs`, `prelude` |
| `DZ_HEADERS_BEGIN`, `DZ_HEADERS_END` | `crates/dz_c/src/runtime/dz_rt.h` |

**Done** (2026-12-24). Warnings are off around the headers, by each compiler's own pragma. clang and `cl.exe` have one name for all
of them. GCC has none, so what its `-Wall -Wextra` and its defaults turn on is listed. The C++ wrappers were built with warnings off
already.

`-isystem` and `/external:I` were not taken: the first changes the order the folders are searched in, and the second needs Visual
Studio 2019 16.10.

Tests: `tests/run/libraries.rs`, `a_librarys_header_warns_of_nothing_in_a_build`.
