---
id: T-0939
title: A change of meaning is said in a module for an older Dazzle
milestone: M12
status: open
kind: feature
area: project
filed: 2026-12-23
---

A change of meaning is worse than a removal: the library builds and does something else. r354, where
`(xs[0], xs[1])` became copies, and r355, where a macro's capture became one value, are two in 0.5.1
(D-0196, point 3).

- Each change that gives code another meaning says how a module for an older release is treated: a warning
  where the meaning differs, or the old meaning kept there. Go 1.22 kept its old loop variables for a
  module whose `go` line is older.
- Judge 0.6's own changes by it as they are decided, and write the rule in the changelog's introduction.
- r354 and r355 are in a patch release and cannot be told apart by a line that says 0.5: look at whether
  either needs the warning.

## Where the code is

| What | Where |
|---|---|
| Reading the line, and this Dazzle's version | `crates/dz_project/src/compat.rs` |
| Where a manifest's line is checked, `for_this_dazzle` | `crates/dz_project/src/lib.rs` |
