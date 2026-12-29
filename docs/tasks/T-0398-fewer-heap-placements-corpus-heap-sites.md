---
id: T-0398
title: "Fewer heap placements: the corpus's heap sites, by reason"
milestone: M22
status: open
kind: feature
area: ownership
---

**The user's aim (2026-12-05):** "almost everything in regions, as much as possible". The
heap should be a deliberate choice, not where a value goes because the compiler could not
follow it (see the memory note on regions as architecture).

**Where it stands (`dz placements`, 2026-12-05, at 21e269d).**

| Program | sites | region | home | result | heap |
|---|---|---|---|---|---|
| `examples/roguelike` | 303 | 117 | 80 | 76 | **30** |
| `tests/bench_programs/roguelike_frames` | 288 | 109 | 77 | 75 | **27** |
| `tests/bench_programs/json` | 25 | 5 | 0 | 14 | **6** |
| `tests/bench_programs/ecs` | 11 | 4 | 0 | 0 | **7** |

`home` is a container's home and `result` the caller's choice, so neither is the heap by
itself; what follows is every site that is.

**Again on 2026-12-15, at 11,000 lines** (T-0138's "The heap sites, gone through"): the
rules and the frame loop have 92 heap sites of 930. 46 are this task's reasons 1 to 5, 19
are `Rc`, `Weak` and threads as §14.6 has them, 1 allocates nothing, and 26 are three
placements short of §14.6's own rules, filed as bugs of their own: T-0669 (a plain field read
as an `if`'s value sends its local to the heap), T-0670 (what a block's value is built from)
and T-0671 (an argument a constructor moves into `self`). DHAT counts 689 heap allocations in
the frame loop's 2,000 turns, most of them levels and log lines in a `World` that is on the
heap because each game replaces it: the replaced-values question below, still the user's.

**Again on 2026-12-29**, after T-1435 and T-1547 (`dz placements` of the whole program, `std` left out as it always is):

| Program | sites | region | home | result | heap |
|---|---|---|---|---|---|
| `examples/roguelike` | 1413 | 476 | 111 | 746 | **79** |
| `tests/bench_programs/roguelike_frames` | 917 | 221 | 110 | 520 | **65** |
| `tests/bench_programs/json` | 61 | 6 | 0 | 51 | **3** |
| `tests/bench_programs/ecs` | 22 | 11 | 1 | 9 | **0** |

So one site in eighteen of the roguelike, where it was one in ten. What is left of them there, before T-1547 took one: 16 are given to a function that keeps them, handles and threads mostly, 11 are kept on only some paths, 9 are assigned to
what is no local of the function, 8 go where something is stored in turn, 8 are moved on once taken out, 6 are taken out. None is a kind this list lacks.

**What T-1546 changes.** The replaced-values question, 1's end and 5, was open because a region kept every value replaced. Since that day a block given back is used again whole, in what is left of it too, so a
value that replaces one in a home costs what it does on the heap, as `region_refilled` shows for lists. That answers the memory half of the user's doubt. The other half, that the value replaced is freed before its place is
used again, is what `free` in a region does already.

**The heap sites by reason, largest first** (roguelike unless named):

1. *"assigned to `world.map`; only a `let` gets a region"* (7; `save.dz`'s loading, `main.dz`'s
   `world = World(…)` on a new game): a value assigned to a field or to a local already
   declared, outside any loop. By the user's model (a value goes at birth to the biggest
   scope that can use it), it goes to the region the field's owner, or the local, lives in.
   **Built for a field of a local (r274, 2026-12-13):** a value assigned to a field or a
   tuple part of a local, held by value, outside any loop the local outlives, goes where the
   local does, as a whole local's did since T-0146; a field assigned that way is assigned at
   most once in the local's life. Found by LangArena's `Binarytrees::Obj`, whose
   `node.left = Box(tree_new(…))` went to the heap: 4.88 s to 0.73 s, 98 to 68 MiB. Four
   sites of `tests/run` left the heap, none of the bench programs'. Left: a field of
   `self` or of a parameter (where the referent lives is not the body's), and a value
   assigned on every pass of a loop, which is the replaced-values question below.
   `bench_ab --instructions` (Linux, clang, 7 runs a side, against 4b961ba9; not measured on
   Windows): every bench program the same instruction count, 1.0000x (`short_threads`
   1.0002x), and time within noise; no bench program assigns this way. `bench_pins` has no
   Linux pins to hold; Windows' are CI's.
2. *"passed to `self.actors` on only some paths"* (5; `shop.dz:60`, `world.dz:112`): built,
   then stored into a container on one branch and dropped on the other. The same model
   says: built in the container's home even if only one branch moves it there; the branch
   that drops it leaves it to the home's release.
3. *"moved to `_`, once taken out of `world`"* (5) and *"taken out by …"* (2): a value
   taken out of a container and moved on, in `save.dz`.
4. *"stored in `level`, which is stored in turn"* (3) and *"stored in two places"* (2): a
   container stored into a container.
5. *"on every pass of a loop"* (`json` 5, roguelike 2, and T-0397): a value made on every
   pass and kept by something the loop outlives, which in a region would grow it by every
   pass's discarded value. A loop-carried local (`best = candidate`, `acc = piece`) could
   live in one of two regions used in turn: each pass builds in the other, and when the
   local takes the new value the region holding the old one is reset. Bounded memory, no
   copy.
6. *"a field's default"* (`ecs`, 7 of its 11 heap sites): a `List` field's default built
   where the struct is made. **Built (2026-12-05):** a default that builds into a field
   keeping an allocator takes its struct's placement, through the constructor or as a
   literal's own site; `ecs` went from 166 heap allocations to 5 (the region chunks and
   the output buffer), `generics` from 113 to 65, every benchmark otherwise unchanged
   (`docs/log/m22-placement.md`). Left: a literal that leaves an owning field out still
   runs its drop in a region (`release.rs`'s `parts` does not count it whole).
7. *A value at its default* (`frame`'s `m_commands`, `raytrace`'s `let mut pixels:
   List<u8>`): not a site at all, so `dz placements` never showed it. **Built (r206,
   2026-12-05):** the checker writes `let x: T` as `T()` and a field left without `= …`
   as a default body calling the same constructor (D-0115, the user's call), or `T{}` for
   a struct with no constructors; `frame` and `raytrace` now make no heap allocation.

**How to go about it (the user's rule: the concrete case first).** One reason at a time,
largest first, starting from the program that shows it: make the case, measure it against
a same-day baseline (`tools/bench_programs.py`, callgrind counts), and extend the region
check (`ties/body.rs`) with the proposer, so the two keep agreeing
(`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`). Reasons 1, 2 and 6
are the user's model as already decided; 5's two regions in turn is a new placement form,
so it is the user's call before it is built.

**Order (the user, 2026-12-05):** reasons 1, 2 and 6 next, once the probes' hole fixes
(T-0374 to T-0397) have landed. Reasons 3 and 4 are looked at after them. Reason 5's two regions in turn: the user is
"not sure about this one, will have to look further into" it, so it is not built until
they decide.

**Replaced values (2026-12-05).** Reading the sites showed reason 1 is not the decided
model after all: `world = World(seed)` on a new game, and `self.map` on every level, are
values replaced over time, and in a region that outlives them each replacement's old value
would stay until the region ends. Reasons 1, 3, 4 and 5 are largely one question: may a
value replaced as a whole own two regions used in turn, built in the one it is not using,
the other reset when it is replaced? **The user wants it measured before deciding**
("I'm afraid this will either use more memory or take longer"): prototype it on the
roguelike's `World` and its maps, and on `json`'s loop, and compare it with the heap on a
same-day baseline: callgrind instruction counts, wall time, and peak and steady resident
memory, including what a reset region keeps of its chunks. Reason 6, a field's default
built where its struct is (all 9 of `ecs`'s heap sites), needs no such question.

**Measured as they run (2026-12-05, valgrind's DHAT).** Sites are not the cost: allocations
are. The roguelike makes about one heap allocation a turn (19,636 over 20,000 turns of
`roguelike_frames`, log messages and new levels; every frame is in regions), `ecs` 166 in
its whole run, `json` 697,000. So two regions in turn could save the roguelike 1–2 ms of
1.3 s, and its heap peak is under half a MiB: it was not built. `json`'s were its whole
parse tree, placed on the heap because `keeps` read `return Json::Object{ members: members
}` as letting the elements go; that is fixed, with a region reusing the blocks its lists
outgrow, which kept the peak where the heap had it: 188.7 to 152.8 ms, 162.0 to 161.5 MiB
(`docs/log/m22-placement.md`). Then, the user's call after seeing every benchmark: a
value held by a `let` and pushed inside a literal (json's `key` and `v`) is stored as
surely as one pushed alone, for 143.8 ms and 170.7 MiB; every other benchmark within 1%.

## Where the code is

| What | Where |
|---|---|
| The proposer, and each heap reason's text | `crates/dz_flow/src/placement.rs` (`kept_in`, `stored_target`, `held_target`, `Refusal` texts) |
| A value assigned to a local or a field of one (reason 1) | `placement.rs`'s `held_target` (the `Assign` arm), `assigned_local`, `field_root`; the check's `region_assign` and `local_root` in `ties/body.rs` |
| The region check | `crates/dz_flow/src/ties/body.rs` |
| Field defaults placed (reason 6) | `placement.rs`'s `result_functions` and `placed_literal`; `dz_c/src/glue.rs`'s `default_except_in` and `field_default_in`; the constructor prologue and `struct_lit` in `dz_c/src/lower.rs` |
| A value at its default written as `T()` or `T{}` (reason 7) | `dz_check/src/check.rs` and `check/`: `default_ctor`, `default_literal`, `Body::default_built`, the `let` with no value and `MemberKind::Field` |
| Counting it | `dz placements <dir>`; the corpus test in `crates/dz_flow/tests/placement.rs` prints "N of M sites placed" per bench program |

**Done when** each reason above is built or decided against, and the table is measured again.

**Decided 2026-12-06 (the user):** **build reason 5's two regions in turn** for a value replaced as a whole (consistency: every value a home), then measure it against the heap on every benchmark on a same-day baseline: time, instructions, peak and steady memory. If it costs time or memory, it goes back to the user before landing.
