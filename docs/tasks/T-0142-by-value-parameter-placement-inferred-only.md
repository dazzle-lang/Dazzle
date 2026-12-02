---
id: T-0142
title: A by-value parameter's placement is inferred only within its module
milestone: M22
status: done
kind: feature
area: ownership
---

From [T-0117](T-0117-memory-placed-by-compiler-regions-result.md): "Where a by-value
parameter ends up is inferred within a module; across modules, and through anything the
compiler cannot see, the default is the heap." r90 settled that placement within a module
is decided per module, so the editor can run it.

**Where the code is**

| Piece | Where |
|---|---|
| Where a value ends up: escapes, holders | `Escape`, `fate`, `holder` in `dz_flow/src/placement.rs` |
| The summary within a module: which parameters stay in the call | `Staying`, `staying_params`, `owner_module` in `dz_flow/src/placement.rs`; checked by `analyse_regions` (`params`, `stays_in_call`) in `dz_flow/src/ties/body.rs` |
| Per-module analysis and its cache | `dz_driver/src/lib.rs` (`Analysis::placements`) |
| Which modules' summaries a body relies on: its own and those below it | `summarised_before`, `dz_flow/src/placement.rs`; the numbering is `order_in_layers`, `dz_project/src/lib.rs` |
| The same summary for what a method stores into `self`, settled module by module | `storing_params`, `dz_flow/src/storing.rs` |
| The tests | `a_parameter_that_stays_in_a_call_into_another_module_takes_the_callers_region`, `dz_flow/tests/placement.rs`; `dz_driver/tests/placement_across_modules.rs`; `tests/run/staying_across_modules` |

**What it is.** A value passed by value to a function in another module goes to the heap,
because the caller cannot see whether the callee only borrows it, drops it, or keeps it.

Within a module it is inferred since 2026-11-02 (`Staying`): a parameter the callee only
reads, borrows, copies or drops, or hands to another such parameter, *stays in the call*, and
what is passed to it keeps the caller's region. The summary is computed from bodies over the
whole program, and `Staying::stays` refuses to use it across a module boundary, except
into `std`, which is fixed and analysed with every program (as `Staying::stores` was
already; 2026-12-01). An implementation's method counts too, reached by a trait call on a
concrete receiver (`staying_owner`): `out += format!(…)` keeps the caller's region. What is
left is to export it with the module's signatures, so that a call into another of the
program's own modules can use it too.

**Why it matters.** A game split into modules (engine, game, UI) loses region placement at
every module boundary. Splitting a program into modules is how §3 wants programs organised.

**What it would take.** A placement summary per function, exported with the module's
signatures as `kills` clauses are, but inferred rather than written: which by-value
parameters the function only borrows or drops, and which it stores or returns. It is
computed from the module's own code and its dependencies' summaries, so each phase stays a
pure function of its input (invariant 3) and the editor can still run placement per module.
Compiler work (`docs/log/`). Whether the summary is shown, as a clause is, is a small design
question.

## Done (2026-12-01)

The summary is inferred per module, in dependency order, and not shown: nothing in the
source says it, and nothing in the language changed. `staying_params` settles each module's
claims against its own and those of the modules settled before it, and `storing_params`
does the same for what a method stores into `self`; modules are numbered in dependency
order already, so a body relies on the summary of its own module and of any below it
(`summarised_before`), never on one that depends on it. A list passed to a function of
another module that only reads it, or hands it on to one that does, is built in the
caller's region; one that function keeps, or hands to a function value, keeps the heap; a
value another module's method keeps on every call goes into a region its loop does not end.
The editor's path places the same, and an edit to the callee's module that changes its
summary changes the caller's placement (`dz_driver/tests/placement_across_modules.rs`).

The roguelike and its benchmark place what they did, and allocate the same (4,430 heap
allocations over 6,000 turns, 0 or 4 frames): their game module is called with references.
`tests/run/staying_across_modules` places 10 of 17 sites in a region, from 4. `place_with`
on `roguelike_frames` runs 1.3% fewer instructions. `docs/log/m22-placement.md` has the
rest.

Whether the summary is shown to a reader, as a clause is, is still the user's question.
