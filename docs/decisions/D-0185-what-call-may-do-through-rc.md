---
id: D-0185
title: What a call may do through an `Rc` while an argument views its value
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-08](../audit-2026-12-22.md#lang-08). T-0794 waits for it.

This is the rule behind T-0794 (AUD-11). Today the caller only learns after the call.

**The audit suggests: refuse it at the call (DZ0420), but by path.** A body that replaces `names` may still be given a view of `children`. Without paths, recursive walks over a tree of `Rc` would be refused, which T-0817 (AUD-40) shows is already too strict in one place.
