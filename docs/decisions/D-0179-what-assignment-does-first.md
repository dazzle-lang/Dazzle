---
id: D-0179
title: What an assignment does first
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-02](../audit-2026-12-22.md#lang-02). T-0797 waits for it.

`b = v` now evaluates `v`, drops the old `b`, then stores (§6, the lowering table). While `drop` runs, `b` still names a dying value, which is how T-0797 (AUD-14) and T-0832 (AUD-33) happen.

**The audit suggests: store first, then drop the old value**, held in a temporary. A `drop` then sees the new state. It costs one move, and the C compiler can usually remove it. Measure it with `bench_ab.py`.
