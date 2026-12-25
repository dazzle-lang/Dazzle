---
id: T-1342
title: The help for a slice's missing `kills` names the clause already written
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

Found at the start of the audit of references and views (RV-03). `fn one(xs: &mut []String, v: String) kills xs sends v to xs`
`{ xs[1] = v }` was refused with "the body needs `kills xs`", which is written. A slice owns nothing, so `kills xs` names no
memory; what the body needs is `kills xs[*]`, and the help says so.

## Where the code is

| What | Where |
|---|---|
| The clause the help writes | `needed`, `crates/dz_flow/src/ties/report.rs` |
| The test | `a_slices_clause_is_widened_to_its_elements`, `crates/dz/tests/fix.rs` |
