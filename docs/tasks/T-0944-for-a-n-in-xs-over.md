---
id: T-0944
title: `for a, n in xs` over an owned array of tuples drops what is moved out twice
milestone: M22
status: open
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A3: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).
