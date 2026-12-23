---
id: T-0946
title: A plain read after an argument's call is not ordered after it
milestone: M22
status: open
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, A5: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

clang and gcc give one value, TCC and cl another.
