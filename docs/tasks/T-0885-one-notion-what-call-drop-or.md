---
id: T-0885
title: One notion of what a call, a drop or a callback may write through a handle, in the ties check
milestone: M5
status: open
kind: feature
area: ownership
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 2.

**One notion of "what this may write through a handle" in the ties check.** AUD-11, 12 and 13 likewise: calls, drops and callbacks from `std` should all ask one function.

Related: T-0794 (AUD-11).
