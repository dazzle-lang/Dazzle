---
id: T-0952
title: `drop` runs on moved-from values in the cases T-0618 missed
milestone: M22
status: open
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A9: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

A consuming `for`, `for` bindings moved in the body, a pack's spread, `spawn`'s arguments.
