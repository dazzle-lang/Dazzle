---
id: T-0938
title: What a release removes still works, or is rewritten, in a module for an older one
milestone: M12
status: open
kind: feature
area: project
filed: 2026-12-23
---

When a release removes a keyword or a spelling, a library made for the one before stops building, though
nothing is wrong with what it does (D-0196, point 2).

- The lexer and the parser are told the module's release line, and accept what that release had.
- Or `dz fix` rewrites it, from a fix on the diagnostic, as `f(scale = 2)` is rewritten today (`DZ0224`).
- Each removal says which of the two it does, in its row of the changelog.
- Done when one removal has gone through it, with a test of a module for the older line and one for the
  newer in a program together. If 0.6 removes nothing, this moves to the release that does.

## Where the code is

| What | Where |
|---|---|
| Reading the line, and this Dazzle's version | `crates/dz_project/src/compat.rs` |
| Where a manifest's line is checked, `for_this_dazzle` | `crates/dz_project/src/lib.rs` |
