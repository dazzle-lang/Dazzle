---
id: D-0190
title: A trait whose methods must be trusted
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-13](../audit-2026-12-22.md#lang-13). T-0803 waits for it.

Behind T-0803 (AUD-20). `ParallelIterate.part` promises that parts do not overlap, and any safe program can write one that breaks it. **The audit suggests: make `part` an `unsafe fn` in the trait**, so writing or calling one needs `unsafe`. It is smaller than adding `unsafe trait`.
