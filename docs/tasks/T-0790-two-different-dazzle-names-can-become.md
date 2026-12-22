---
id: T-0790
title: Two different Dazzle names can become one C name, and one function replaces the other
milestone: M4
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-07](../audit-2026-12-22.md#aud-07): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

It also covers modules `a_b` and `a::b`, whose C names and files clash: D-0188 allows the two in one
program, so both must differ, the file names on a system that ignores case too.

## Where the code is

| Piece | Location |
|---|---|
| The rules, a table of the marks at the top | `crates/dz_c/src/names.rs` |
| A type's name | `mangle`, `mangle_exact` in `crates/dz_c/src/types.rs` |
| A function's name, and the report when two meet | `member_name`, `impl_fn_name`, `already` in `crates/dz_c/src/lib.rs` |
| A module's files | `module_stem` in `crates/dz_c/src/lib.rs`, used by `crates/dz/src/reuse.rs` |

**Done** (2026-12-22): the C names are made in one place, one for each Dazzle name, and modules `a_b`
and `a::b` build side by side (D-0188). `tests/run/clashing_names` has a pair for each kind of name.
A method called `drop` no longer runs as the type's drop: that was such a clash too, and `DZ0221`
always said it does not run. Only names that could clash changed, so `game_World__step` is the same.
