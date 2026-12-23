---
id: T-0943
title: Writes through an `Rc` by code called implicitly are not seen
milestone: M22
status: open
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A2: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

A `for`'s iterator methods, `sort`'s `cmp`, field defaults. In `parallel` they are data races.
