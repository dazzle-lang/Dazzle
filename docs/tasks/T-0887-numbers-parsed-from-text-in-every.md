---
id: T-0887
title: Numbers parsed from text in every numeric type
milestone: M12
status: done
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 4.

**Numbers from text in every type.** Text has `parse_i64`, `parse_u64`, `parse_f32` and `parse_f64` only, and `parse_i32` suggests `parse_f32`. A generic `parse<i32>()`, or one per type.

**Done 2026-12-28 (r516).** One method per type, as `parse_f32` was: `parse_i8` to `parse_usize` in
`crates/dz_project/src/std/text/text.dz`, over `parse_i64` and `parse_u64`. `tests/run/whole_numbers_read`.
