---
id: T-0959
title: `#[no_heap]` misses the heap in code called implicitly
milestone: M22
status: open
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A13: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

Its cause may be A2's, in the no-heap check.
