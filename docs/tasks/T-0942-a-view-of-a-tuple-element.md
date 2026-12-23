---
id: T-0942
title: A view of a tuple element that is not in a local tuple outlives its owner
milestone: M22
status: open
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A1 and A10: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

A10, valid moves and assignments of such an element refused, has the same cause.
