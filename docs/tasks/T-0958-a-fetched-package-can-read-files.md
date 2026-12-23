---
id: T-0958
title: A fetched package can read files outside its checkout
milestone: M22
status: open
kind: bug
area: packaging
filed: 2026-12-23
---

From the audit of 2026-12-23, B7: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

By `#load`, a recipe's `root` beside `git`, `import`, and a symlink.
