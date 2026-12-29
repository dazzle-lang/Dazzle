---
id: T-1557
title: C functions that Linux declares for C++ alone passed the check and did not build
milestone: M12
status: done
kind: bug
area: backend
filed: 2026-12-29
---

Reported from a real project, as a recipe's `defines` that did not reach C's own headers. That is as §15.1 has it: a recipe's `defines` build its sources, and `[cpp]`'s are for every file. `defines = ["_GNU_SOURCE"]` in `[cpp]` did build it.

The bug was another: with no define at all `dz check` took `sched_getaffinity`, and as well `clock_gettime` and `usleep`, and the C compiler refused each as undeclared. A header is read as C++, and a C++ compiler defines `_GNU_SOURCE` on Linux and
for the web, by which glibc and musl declare them; the C is compiled as strict C11, with which they do not. The C defines it too now, before its first header, and so does a header that is read again as C.

## Where the code is

| What | Where |
|---|---|
| The define | the head of `crates/dz_c/src/runtime/dz_rt.h` |
| A header read as C | `c_arguments`, `crates/dz_cppimport/src/clang.rs` |
| The test | `tests/run/c_functions_of_linux` |
