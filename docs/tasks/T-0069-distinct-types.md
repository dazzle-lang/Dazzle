---
id: T-0069
title: Distinct types
milestone: none
status: dropped
kind: design
area: language
---

**design: distinct types**, e.g. `type Radians = distinct f32`, as in Odin. Catches
degrees against radians and pixels against world units at compile time; fits the rule
that no numeric conversion is implicit.

**Decided 2026-12-06 (the user):** **not wanted**: a one-field struct with the operator traits does what `distinct` would.
