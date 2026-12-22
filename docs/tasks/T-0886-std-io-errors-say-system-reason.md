---
id: T-0886
title: `std/io`'s errors say the system's reason
milestone: M12
status: open
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 3.

**Error messages that say why.** `cannot open /etc/hostname` was "too many open files". Add the system's reason to `e.message` in `std/io`.
