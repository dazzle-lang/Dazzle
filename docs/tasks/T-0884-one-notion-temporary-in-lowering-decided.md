---
id: T-0884
title: One notion of a temporary in the lowering, decided once on the HIR
milestone: M4
status: open
kind: feature
area: codegen
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 1.

**One notion of a temporary in the lowering.** AUD-02, 25 and 26 are three faces of one thing: each place in `lower.rs` decides for itself who owns a value. Deciding it once, on the HIR, would close the class. It is also what a second backend (T-0343) will need.

Related: T-0785 (AUD-02).
