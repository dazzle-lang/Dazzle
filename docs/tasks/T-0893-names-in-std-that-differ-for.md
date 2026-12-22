---
id: T-0893
title: Names in `std` that differ for no reason: `byte_len`, `IDENTITY`
milestone: M12
status: open
kind: design
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 10.

**Names that differ for no reason:** `&str.byte_len` is a field and `String.byte_len()` a method. `Quat::IDENTITY` is a constant and `Mat4::identity()` a function. Settle these before 1.0.
