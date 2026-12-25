---
id: T-1198
title: A header only C reads, with an array parameter, was taken for C++
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by a test of function values. A header that C++ does not compile, one with `_Bool` or `restrict` say, is read as C (T-0405). Where a
function in it takes an array, `void at(float to[3])`, the import had the header as C++, since a reference is C++'s and an array
parameter is one here. `dz` then wrote C++ wrappers over it, and the link failed: "could not find something the program calls".

## Where the code is

| What | Where |
|---|---|
| whether a header is C or C++ | `crates/dz_cppimport/src/clang.rs`, where the `Header` is made; `push_cpp` |

**Done** (2026-12-25). What only C reads is C.

Tests: `crates/dz_cppimport/tests/import.rs`, `a_header_only_c_reads_is_c_whatever_its_parameters`; `tests/run/c_members`, whose
header has both.
