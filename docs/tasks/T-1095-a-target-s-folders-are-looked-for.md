---
id: T-1095
title: A recipe's folders for one target had to exist while another was built
milestone: none
status: done
kind: bug
area: interop
filed: 2026-12-24
---

GAME-44 of `docs/audit-game-2026-12-24.md`. `include_dirs = ["only-for-a-page"]` under
`[cpp.libs.maths.target.web]` was DZ0004 on the desktop where the folder was missing. It holds a
library built by Emscripten, so a machine that had never made a page could not build for itself.

A table for a target that is not being built is read into lists that are dropped. They say so now, and
`include_dirs` and `lib_dirs` in them are not looked for; the same in `[cpp.target.<os>]`. Its keys,
types and `sources` are checked everywhere as before: a source is in the repository, so one that is
missing is a mistake on every machine, where a folder may be a build's output.

A folder misspelt for another target is now found only when that target is built.

Test: `a_folder_of_another_target_is_looked_for_when_that_target_is_built`.

## Where the code is

| What | Where |
|---|---|
| A table's lists, and whether they are for another target | `Lists` in `crates/dz_project/src/lib.rs` |
| Reading the tables, and the folders | `cpp_config` and `cpp_section` in `crates/dz_project/src/native_keys.rs` |
| The test | `crates/dz_project/tests/manifest_keys.rs` |
