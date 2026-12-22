---
id: D-0188
title: Two versions of one module in one program
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-11](../audit-2026-12-22.md#lang-11). T-0791 waits for it.

Behind T-0791 (AUD-08). **The audit suggests: refuse it now**, with an error that names both paths. Supporting it needs unique C names per package and a way to tell the types apart in messages, and nobody has asked for it yet.
