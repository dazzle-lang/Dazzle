---
id: T-0159
title: "Delete Allocators::Global, Allocators::Temp and TempArena: nothing outside std names an allocator"
milestone: none
status: done
done: r251, 2026-12-10
kind: feature
area: stdlib
---

**Done, r251 (2026-12-10).** `Allocators::Temp`, its static and `TempArena` are deleted
(`temp_arena.dz` is gone from `STD_SOURCES`). The `Allocator` trait, `Allocators` with its
`Global`, `Heap`, `ScopeArena` and `OwnerArena` are `pub(module)`: `std` is one module, so
its files and the compiler's lookups by name still reach them, and a program naming one gets
`DZ0301` with a help saying the allocators are `std`'s and where raw memory comes from.
`Allocators::Global` stays, as `std`'s name for its heap, which the compiler reaches by name
(a container's default `m_allocator`, `no_heap`'s rule), and which the user's decision
keeps underneath: "`std` keeps its own heap underneath, which no program names".
`#placement` outside `std` is `DZ0917` (`placement()` in `dz_check/src/check.rs`), so
`DZ0579` and `DZ0587` now arise only in `std`, and their `dz explain` entries say so.

The programs that took raw memory from `Global` (`tie_guard`, `thread_statics`, `iterator`,
`generics`) import `malloc` and `free` from `stdlib.h` with a recipe, as
`examples/ownership` does; `tests/run/allocators` is deleted; `elements_guard` is rewritten
over a `List<String>` with regions off, so the blocks it watches are tracked;
`region_stack` and `former_cpp_errors` reach memory through a `List` or an array, and
`region_arena` keeps what goes through placement. The arena's API, one call at a time, has
no test a program can write now: T-0532. `dz/tests/run.rs` dropped
`a_tracked_build_reports_leaks_and_bad_frees` (frees into an allocator no program makes)
and rewrote `a_tracked_build_poisons_what_it_frees` over a region's list.

Also: an `impl Drop for S<T>` whose `T` did not resolve no longer costs the struct its
`drop` (`special_owner` in `dz_check/src/impls.rs` reads an argument that is an error as
the parameter it was meant to be), so the name error is the only one; the editor-mode
corpus found it.

**Where the code is** (as of r251)

| Piece | Where |
|---|---|
| `Allocators::Global` and its static, `std`'s own | `dz_project/src/std/memory/allocators.dz` |
| The trait and `std`'s allocators, `pub(module)` | `allocator.dz`, `heap.dz`, `scope_arena.dz`, `owner_arena.dz` in `dz_project/src/std/memory/` |
| The help for a program naming them | the `hidden_in` arm in `dz_resolve/src/walk.rs` |
| `#placement` outside `std`, `DZ0917` | `placement()` in `dz_check/src/check.rs`; `PLACEMENT_OUTSIDE_STD` in `dz_diag/src/codes.rs`; `dz_diag/explain/check.md` |
| The mistake, end to end | `tests/errors/allocators_are_std_s_own.dz`; typeerrors' `Unsafely` |

**Before, as it was planned:**

Decided by the user on 2026-11-03: the allocators will eventually be deleted. r104
(T-0119) took them out of ordinary code, since the compiler places memory (spec §14.6,
D-0091), but kept `Allocator`, `Allocators::Global` and `Allocators::Temp` for raw memory.
So a program can still write `Allocators::Global.alloc(…)`, outside `unsafe` even, which
the site's playground and ownership tour did until 2026-11-03. Deleting them leaves the
compiler's placement as the only way memory is chosen; `own` stays for what a C library
hands over.

A language change when it lands: a §21 row, §14 and §14.2 rewritten (15 mentions of the
two in the spec), and the decisions it revises (D-0047, D-0091's "kept for raw memory").

**Open, for the user:** whether the `Allocator` trait itself stays public, for a program's
own container that takes `#placement` (r104), or becomes `std`'s alone; and what a program
that wants raw memory of its own does then (import `stdlib.h` with a recipe, as
`examples/ownership` and spec §14 describe).

**Decided 2026-12-06 (the user):** **delete `Allocators::Global`, `Allocators::Temp` and `TempArena`**, and make the `Allocator` trait `std`'s alone: "we proved before that allocators were a really big issue in Dazzle's memory architecture due to ties". `std` keeps its own heap underneath, which no program names; a program that wants raw memory imports `stdlib.h` with a recipe.
