---
id: T-0807
title: Assigning a whole base through `&mut Base` overwrites the derived struct's fields
milestone: M4
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-24](../audit-2026-12-22.md#aud-24): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**Needs the user's decision first**: D-0191.
