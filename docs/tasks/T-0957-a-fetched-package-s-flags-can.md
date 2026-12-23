---
id: T-0957
title: A fetched package's `flags` can run a command and write outside the project
milestone: M22
status: open
kind: bug
area: packaging
filed: 2026-12-23
---

From the audit of 2026-12-23, B6 and B8: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

What `flags` may hold is a question for the user: a list of allowed ones, or a stated trust.
