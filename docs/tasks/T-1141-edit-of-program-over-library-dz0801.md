---
id: T-1141
title: An edit of a program over a library ends in DZ0801 until build/ is deleted
milestone: none
status: done
kind: bug
area: incremental
filed: 2026-12-24
---

Found by the second audit (WT-29); there since 0.5. A program whose library has
`pub struct Bus { pub queue: List<i32>  pub n: i32 }` and that writes `Bus{ n: 3 }` builds, and
after any edit of the program every build says

    error[DZ0801]: a call of Ctor { owner: SymbolId(36), index: 0 }, whose body the prototype cannot find

until `build/` is deleted. The same for a method a library's type inherits from its trait.

## The cause

The build after an edit makes the generic instances of the modules it lowers only
(`dz_mono::monomorphize_only`). A module asks for what the types it declares hold, and has the
bodies its implementations inherit; the program's module asked for neither where the type or the
implementation is a kept module's.

## Where the code is

| What | Where |
|---|---|
| a kept module's types and inherited methods, asked for by the module that uses them | `dz_mono/src/lib.rs`, `Worklist::left_out`, `visit_fields`, `inherited` |
| what is missed all the same: every module's instances, the same modules lowered | `Mono::missed`, `Mono::noted`; `dz/src/cbuild.rs`, where `mono.missed()` is asked |
| the test | `tests/run/kept_instances`; `kept_library_instances` in `dz/tests/incremental.rs` |

## Done (2026-12-25)

Both: the instances are asked for, which keeps such an edit as fast as another, and a lookup that
finds nothing while only some modules have theirs is noted, so the build makes every module's and
lowers the same modules again rather than stop or write other C. `DZ_INCREMENTAL=verify` says when
that happened. The test program fails before the change, with four errors.
