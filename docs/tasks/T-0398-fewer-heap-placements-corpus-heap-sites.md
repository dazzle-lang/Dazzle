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

**The heap sites by reason, largest first** (roguelike unless named):

1. *"assigned to `world.map`; only a `let` gets a region"* (7; `save.dz`'s loading, `main.dz`'s
   `world = World(…)` on a new game): a value assigned to a field or to a local already
   declared, outside any loop. By the user's model (a value goes at birth to the biggest
   scope that can use it), it goes to the region the field's owner, or the local, lives in.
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
   where the struct is made.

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

## Where the code is

| What | Where |
|---|---|
| The proposer, and each heap reason's text | `crates/dz_flow/src/placement.rs` (`kept_in`, `stored_target`, `held_target`, `Refusal` texts) |
| The region check | `crates/dz_flow/src/ties/body.rs` |
| Counting it | `dz placements <dir>`; the corpus test in `crates/dz_flow/tests/placement.rs` prints "N of M sites placed" per bench program |

**Done when** each reason above is built or decided against, and the table is measured again.
