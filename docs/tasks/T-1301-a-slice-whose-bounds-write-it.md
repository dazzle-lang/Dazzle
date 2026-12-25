---
id: T-1301
title: A slice's bounds that write the slice cut the new one
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

Found by hand at the start of the audit of references and views (RV-05). What is cut is complete before the bounds run
(spec §7.2), and `v[{ v = w  1 }..]` cut `w`. An index was right (T-0961).

## Built

The slice is put in a local first where a bound may write the variable that holds it.

## Where the code is

| What | Where |
|---|---|
| The order | `slice_range`, `crates/dz_c/src/lower/places.rs` |
| The test | `tests/run/argument_order` |
