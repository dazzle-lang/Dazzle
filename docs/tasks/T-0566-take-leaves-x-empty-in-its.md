---
id: T-0566
title: take leaves x empty in its own home, not on the heap
milestone: M22
status: done
kind: feature
area: memory
---

**Decided by the user on 2026-12-11:** "it shouldn't move to the heap". `take(&mut x)` leaves
`x` at its defaults, as now, but built in `x`'s own home: a list in a region stays in that
region once taken, and what it grows next goes there too.

## Why

`take` is `let fresh: T; return replace(x, fresh)`, and a default built where nothing placed
it is the heap's (`Allocators::Global`, `List`'s `m_allocator` default). So `x` moves to the
heap halfway through its life, while the checker and `dz placements` still say its region.
D-0097 says a value's home follows from where it was placed, and it keeps it.

T-0564 found this in `ecs_frames`: `apply` takes `cmds.seen`, and the next frame's lists,
"home: where `cmds` lives", read the heap from it, 87,000 page faults over 200 frames. T-0564's
fix reads a container's home through all its parts, which works around it only while one part
was never taken. It does not help when:

- the container is itself the taken value: `let batch = take(&mut self.pending)`, then
  `self.pending.push(…)`, the double buffer (an event queue, a command list swapped each
  frame), everyday game code, and every frame of it on the heap;
- every part of a container was taken.

Safe by construction: the emptied `x` is in the home it already had, so nothing lives longer
than it did and the ties check has nothing new to prove. What a program means does not change,
only where `x`'s next growth goes.

## The plan

1. **A bench program for the double buffer**, which the suite lacks (`ecs_frames` no longer
   shows it after T-0564): a queue taken and refilled every frame, in a region that recurs
   and in one that lives the whole run (`main`'s).
2. **Place `take`'s default in `x`'s home**: `let fresh: T` in `take` gets the placement
   "home: where `x` lives", which placement already has (`Target::Home`, D-0097); or `take`
   passes `x`'s allocator to the default. Check `replace` and a moved-from local's reset too,
   and whether other `std` functions that leave a value at its defaults do the same.
3. **The risk**: in a region that lives the whole run, each frame's new list goes in that
   region instead of the heap. If the region does not reuse what earlier frames freed (holes,
   `docs/memory.md` section 5; an outer region growing on the heap, section 7), peak climbs
   where the heap stayed flat, which the rule of 2026-12-11 (`CLAUDE.md`, "What a change to
   memory may trade") counts as worse. If so, a bounded form: `x`'s home when it is a region
   that recurs, the heap otherwise; and say which in `docs/memory.md`.
4. **Measure**: `tools/bench_ab.py` and `tools/bench_pins.py`, the table here, every worse
   row explained or fixed; re-pin moved rows; read every line of `dz_flow`'s
   `what_the_corpus_sends_out_of_a_region_is_pinned` diff.
5. **Say it in the spec**: §6's paragraph on `take` and `replace` (D-0141) says `take` "leaves
   `x` at its defaults"; add "in `x`'s own home", with a note in D-0141. Where memory goes is
   not what a program means, so likely no §21 row; check with the user if unsure.

## What was built

**Why it was on the heap.** `take`'s `let fresh: T` had no expression: the checker builds
`let v: List<i64>` as a call of `List`'s constructor, which placement places, but for a type
parameter it left the `let` with none, and the C built the instance's field defaults, whose
allocator is the heap's. So it was no site, and placement never saw it.

- **`let x: T` for a type parameter is an expression, `ExprKind::Defaults`**
  (`dz_check`'s `default_built`), and a site (`placed_defaults`). Each instance builds it as
  `let x: U` is built where `U` is written: by the constructor that needs no argument, its
  defaults given, or as a literal of field defaults, in the placement chosen
  (`dz_c`'s `Lower::defaults`). This also runs that constructor where it only took the
  field defaults before, as the concrete `let` always did.
- **A function's `sends v to x` places `v` in the home of what `x` lends**
  (`home_argument`), as a method's `sends v to self` did; and a `let` given to a function
  call, even one returned, counts as given as surely as an argument
  (`storing::stored_after_let`). So `take`'s `fresh`, passed to `replace(x, fresh)`, is
  "home: where `x` lives", read per instance (`home_placement`): `x->m_allocator` for a list,
  the heap for a type that keeps none.
- **The risk, met where it was not expected.** In `main`'s region the queue taken every frame
  was better at once: slots and the discard reuse what each frame drops. In a region that
  recurs, a level's, it was 412 MiB by the level's 100th frame against the heap's 10.8: the
  emptied list grew at the region's top, moved up past the labels pushed between its
  events, while each frame's batch was dropped below it, a hole, and a recurring region kept
  every one until the level ended. A queue alone in its region grows in place and does not
  show it. Not the loop rule's
  case: placement keeps a value rebuilt each pass into a longer-lived local on the heap, but
  `take`'s loop is in its caller. Fixed in the allocator: in a region that recurs and holds
  a hole of `SCOPE_BIG` or more, a big array growing in place moves to a slot, as in one
  opened once (`ScopeArena::holds_big_hole`, `docs/memory.md` section 4), and the slot the
  batch gives back is the next frame's. 11.8 MiB, 47% faster than the heap.
- **`tests/bench_programs/double_buffer`**, in Dazzle, C++ and Rust: an event queue taken
  and refilled every frame, `level` (a function's region) and `run` (`main`'s).
  `tests/run/region_stack`'s rule 11 holds the allocator's rule: a level opened a second
  time, its queue taken each frame with labels pushed between, stays bounded. Without
  `holds_big_hole` it grew 150 MiB and printed `false`.
- **What the suite found.** The region check followed a value into its home only through a
  method's `sends v to self`, so it refused what the proposer now placed through a
  function's: `home_sent_roots` reads a function's `sends v to x` too. That moved
  `staying_across_modules`' `filed` list, given to `report::file`, from the heap into the
  home of the list it is filed in, and the `handed` case of `dz_flow`'s placement tests
  likewise. `DZ0590`, a generic `let x: T` instanced with a type that has no defaults, looked
  for a `let` with no value, which `take`'s now has: `dz_mono` and the release check read a
  `Defaults` value as one.
- **Measured** on Windows (i5-13500, clang, `--release`), `tools/bench_ab.py`, the last
  commit (2b5070d2) against this, 7 runs a side:

  | program | ms before | ms after | | MiB before | MiB after | faults before | faults after |
  |---|---|---|---|---|---|---|---|
  | `double_buffer` | 2717.4 | 1329.8 | 0.489x | 10.8 | 11.8 | 1,104,898 | 4,696 |
  | `double_buffer run` | 2623.7 | 1362.1 | 0.519x | 10.1 | 8.7 | 1,107,131 | 3,160 |

  Every other program kept its peak and its faults. `double_buffer`'s 1 MiB more (9%) buys
  51% of its time, inside the rule's cap of 10% or 4 MiB. Times marked or past 3%:
  `frame_systems` 1.055x, `load_once` 1.071x and `ecs_frames kept alone` 1.024x, which were
  0.999x, 0.986x and 1.018x run again, 15 a side; `ecs_frames`' default form 1.059x then
  1.105x, while its threaded forms moved both ways in the same runs (`kept lent` 0.939x).
  Its two binaries timed alternately, 40 runs each: the default form 0.995x by median and
  0.991x fastest, `kept alone` 1.009x and 0.996x. Noise: the default form calls neither
  `take`, and the C differs only in `take`'s two instances and `realloc`'s added test. Not
  measured on Linux or macOS.
- `replace` needed nothing: `v` is the caller's, placed by its `sends v to x`. A moved-from
  local is not reset to its defaults (it cannot be read again until it is assigned), and no
  other `std` function builds a value at its defaults.
- **Pins** (2026-12-12), from CI run 48976130331 on this branch, its Windows rows only, as
  `bench_pins.py` printed them: the whole suite passed on Linux first (81 test binaries).
  `double_buffer` and `double_buffer run` are new rows, clang 12564 and 9332 KiB, cl 12556
  and 9328. `ecs_frames`' default form moved "better", 14644 to 13404 KiB on clang and
  14672 to 13368..14424 on cl, and it is noise, not this task: its peak falls on two modes
  about 1 MiB apart from one run to the next with the same `dz` (the note on the tolerance in
  `tools/bench_pins.py`), and the
  same CI step on master at 2b5070d2 measured [13824, 13408, 14036] on clang against this
  branch's [14404, 13392, 13404], the same two modes, with the median on the low one this
  time. Every other row was about 360 KiB under its pin on both runs alike, the runners'.
  The clang pin, a single number since its runs spread 1012 KiB, just under the 1024 KiB
  tolerance, still admits both modes (up to 14428).

## Where the code is

| Piece | Where |
|---|---|
| `take`, `replace` | `crates/dz_project/src/std/core/take.dz`, `replace.dz` |
| `let x: T`'s defaults, an expression | `crates/dz_hir/src/lib.rs`: `ExprKind::Defaults`; `crates/dz_check/src/check.rs`: `default_built` |
| Placed as a site | `crates/dz_flow/src/placement.rs`: `placed_defaults`, `home_argument`, `surely_stored_into`; `crates/dz_flow/src/storing.rs`: `stored_after_let` |
| Built per instance | `crates/dz_c/src/lower.rs`: `Lower::defaults` |
| A recurring region's big array, to a slot | `crates/dz_project/src/std/memory/scope_arena.dz`: `realloc`, `holds_big_hole` |
| `List`'s default allocator, the heap | `crates/dz_project/src/std/collections/list.dz`: `m_allocator: ^mut Allocator = Allocators::Global` |
| A default built with no placement gets the heap | `crates/dz_c/src/lib.rs`: `heap_placement_text`; `crates/dz_c/src/lower.rs`: `heap_placement`, `call_placement` |
| Placement in a container's home | `crates/dz_flow/src/placement.rs`: `Target::Home`, `home_path`, `home_paths` |
| How the C reaches a home (T-0564) | `crates/dz_c/src/lower.rs`: `home_placement` |
| The spec | `docs/spec/06-value-semantics-ownership-copy.md`, the paragraph on `take` and `replace`; `docs/decisions/D-0141-take-replace-optional-none-through-reference.md` |
