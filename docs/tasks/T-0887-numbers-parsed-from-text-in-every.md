---
id: T-0887
title: Numbers parsed from text in every numeric type
milestone: M12
status: open
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 4.

**Numbers from text in every type.** Text has `parse_i64`, `parse_u64`, `parse_f32` and `parse_f64` only, and `parse_i32` suggests `parse_f32`. A generic `parse<i32>()`, or one per type.
