---
id: T-0873
title: A ledger of drops
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-02](../audit-2026-12-22.md#test-02), which says what to cover.

The program the audit used is `tools/drop_ledger.dz`. It says WRONG for the shapes AUD-02, AUD-25 and AUD-26 break, so it is not in `tests/run/` yet. This is done when those three are fixed and it is a program there, expected to print no `WRONG`.

Related: T-0785 (AUD-02).

**Done** (2026-12-22): AUD-02, AUD-25 and AUD-26 are fixed, and the ledger is `tests/run/drop_ledger`: 168 right, 0 wrong. A shape that goes wrong prints its name and its counts.
