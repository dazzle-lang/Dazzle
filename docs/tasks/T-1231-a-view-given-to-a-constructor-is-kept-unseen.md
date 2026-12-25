---
id: T-1231
title: A view a constructor keeps through its base or a `view T` field is followed by nothing
milestone: M22
status: open
kind: bug
area: flow
filed: 2026-12-25
---

**Critical.** Found while fixing T-1221. A constructor that hands a view to its base's, or keeps one in a field of
type `view T`, says nothing of it, and its caller is told nothing: the value may outlive what it views.

## Where the code is

| What | Where |
|---|---|
| a base stored as a view | `crates/dz_check/src/collect.rs`, `collect_base` |
| what a constructor keeps | `crates/dz_flow/src/ties/body/regions.rs`, `kept_in_field` |
| `DZ0414` on a constructor | `crates/dz_flow/src/ties/report.rs`, `report_kept` |
