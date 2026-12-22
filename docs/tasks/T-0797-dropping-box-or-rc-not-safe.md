---
id: T-0797
title: Dropping a `Box` or `Rc` is not safe when the value clears its own slot
milestone: M12
status: open
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-14](../audit-2026-12-22.md#aud-14): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0179 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `weak.dz`, about line 32
- `box.dz`, about line 79
- `rc.dz`, about line 64
