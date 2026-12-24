---
id: T-1006
title: File::write of a path, and a cast between function types, name what to use
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-24
---

GAME-25 and GAME-22 of `docs/audit-game-2026-12-24.md`. `File::write(&path, "text")` said that a `&Path` does not
inherit from `File`. `f as fn(i32) -> i32` said what `as` converts, and not that one function type becomes
another through its address (§10.6, D-0160), which was there all along.

## Where the code is

| What | Where |
|---|---|
| `Type::method(x)` of another type | `crates/dz_check/src/check/trait_calls.rs`, `qualified_base_call`, `function_for_args` |
| a cast that is refused | `crates/dz_check/src/check/operators.rs`, `refused_cast` |

**Done** (2026-12-24). The first names a function of the type that needs no value, whose name starts as the
method's does and whose parameters are what was given: `File::write_text`, or `File::write_bytes` for bytes. It
works for any type. The second writes `f as ^void as fn(i32) -> i32`. Tests:
`tests/errors/{file_write_a_path,fn_cast_to_another_fn}.dz`; the cast was run by hand.
