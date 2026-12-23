---
id: T-0937
title: A library made for an older Dazzle that does not build says so once
milestone: M12
status: open
kind: feature
area: project
filed: 2026-12-23
---

A library whose `dazzle` line says 0.5, read by 0.6, may use what 0.6 refuses. Its user then reads errors
in code that is not theirs, with nothing saying that a newer version of the library is what they need
(D-0196, point 1).

- One note, above the first error in the module: "`raylib` was written for Dazzle 0.5, and this is 0.6:
  look for a newer version of it". Only where the module's release line is older than this Dazzle's, and
  it has an error. Never for the program's own module without saying it differently: that one is the
  user's to change, and `dz fix` may do it.
- Nothing when the module builds.
- A dependency with an error and no `dazzle` line: say that it does not state which it was made for.
- The line is not kept on `Module` today: it is checked as the manifest is read, and dropped.

## Where the code is

| What | Where |
|---|---|
| Reading the line, and this Dazzle's version | `crates/dz_project/src/compat.rs` |
| Where a manifest's line is checked, `for_this_dazzle` | `crates/dz_project/src/lib.rs` |
