---
id: T-0335
title: A module with no heap, and a target with none: how they are spelled
milestone: none
status: open
kind: design
area: ownership
---

Left by [T-0143](T-0143-placement-under-memory-budget-or-with.md) and
[D-0144](../decisions/D-0144-no-heap-function-and-what-it-calls.md). The user chose option A,
"an attribute on a function or a module", on 2026-12-01. The function form is built
(`#[no_heap]`, r186). A module has no attribute syntax: a module is its `dazzle.toml` (§3.1),
so how a whole module is marked is a spelling for the user to choose. Option B, a whole
target with no heap for M17, was not chosen then and waits with it.

**Where the code is**

| Piece | Where |
|---|---|
| The check, over the marked bodies and everything they reach | `crates/dz_flow/src/no_heap.rs` (`check`, `any_marked`) |
| Where the driver runs it | `analyse_selecting` in `crates/dz_driver/src/lib.rs`, after placement |
| A function's mark | `FnSig::no_heap` in `crates/dz_check/src/lib.rs`, read in `fn_sig` |
| The manifest's `[module]` and `[build]` tables | `crates/dz_project/src/lib.rs` |

**The question for the user.** Possible spellings, each marking every function of the module
as `#[no_heap]` would:

1. **`[module] no_heap = true`** in the module's `dazzle.toml`: the module's own setting, as
   `name` and `sources` are; a dependency keeps it whoever uses it.
2. **`[build] heap = false`** in the root manifest (T-0143's option B): the whole program,
   every module and `std`, for a target with no heap at all; `main` and its setup included.
3. **Both**: 1 for a module of real-time code inside an ordinary program, 2 for M17.

What to build once chosen: `check` takes the marked bodies from the manifest as well as from
attributes; for 2, `std`'s own setup (`Process::args`, the region pool's first chunk) has to
be looked at, since it allocates on the heap before `main` runs.

**Parked, 2026-12-02 (the user's call): not necessary now.** `#[no_heap]` on a function covers
the real-time cases; a module or target with no heap waits for M17, if it comes.
