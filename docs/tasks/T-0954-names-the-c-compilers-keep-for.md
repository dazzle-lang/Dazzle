---
id: T-0954
title: Names the C compilers keep for themselves break the generated C
milestone: M22
status: open
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A12: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

`asm` and `typeof` on TCC, `environ` on Windows, `static_assert` on clang and cl, and fields named `_Bool`, `_Atomic`, `__LINE__`, `__func__`.
