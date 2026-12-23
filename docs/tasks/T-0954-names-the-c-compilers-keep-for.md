---
id: T-0954
title: Names the C compilers keep for themselves break the generated C
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A12: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

`asm` and `typeof` on TCC, `environ` on Windows, `static_assert` on clang and cl, and fields named `_Bool`, `_Atomic`, `__LINE__`, `__func__`.

**Done** (2026-12-23): A field, a local or a parameter called what some C compiler keeps for itself is set apart as `int`
was. The keywords are GNU C's and C23's as well as C11's; the small-letter macros are those of the
headers the output includes; and a field starting with `__`, or `_` and a capital, is marked, since C
keeps all of those (`_Bool`, `__func__`, `__LINE__`).

`tests/run/compiler_words`.

## Where the code is

| What | Where |
|---|---|
| the words | `crates/dz_c/src/names.rs`, `is_keyword`, `is_reserved`, `field` |
