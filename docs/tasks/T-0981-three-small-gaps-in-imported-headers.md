---
id: T-0981
title: Three small gaps in imported headers
milestone: M22
status: open
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B26 and B27 and B28: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

An unnamed bit-field listed, a class with member initialisers and no constructor refused, and a C++ `int (&a)[4]` parameter said to wait for a task that is done.
