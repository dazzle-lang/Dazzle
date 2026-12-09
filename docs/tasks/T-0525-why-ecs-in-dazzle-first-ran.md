---
id: T-0525
title: Why an ECS in Dazzle first ran 1.6x Goose's time, and what is left to look at
milestone: M15
status: open
kind: feature
area: bench
---

**Written on 2026-12-09, at the user's request, to come back to another day.** The user's
concern: "the dazzle code has so many issues initially but you were able to improve it, but
goose was just optimized out of the bat, and that worries me a bit." This file is the record
of what was found, and what is still open. The tasks it names hold the detail.

## The program

A generic ECS written in Dazzle, Odin, Goose and Valk (Zane dropped: its optimised build took
3 minutes), in `langbench/ecs` beside this checkout, outside the repository: a library
(sparse-set storages found by type at run time, systems as function values, variadic
queries) and a game on it, 10 components, 11 systems, 60,000 units over 200 frames. Two
stages run their systems in a `parallel` block when given `parallel`. Every version prints
the same checksum in both modes. `langbench/ecs/RESULTS.md` has the table; Claude wrote all
four versions, asked to write each naturally, without tuning.

Serial, as published: Goose 0.368 s, Dazzle 0.605 s, Odin 0.693 s, Valk 0.722 s. In
parallel Dazzle gained 19% (0.489 s), Odin 10%, and Valk and Goose lost time.

## Where Dazzle's time went, against Goose

Per system, ms over 200 frames, on an idle i5-13500, timed inside the program:

| System | Goose | Dazzle as published | Dazzle with the three changes below |
|---|---|---|---|
| physics (four queries, in place) | 45-50 | 50 | 39 |
| fire | 27-31 | 33-36 | 32 |
| expire (despawns) | 13-16 | 21-24 | 20-22 |
| snapshot: scan (a 55,000-entry list) | 40-44 | 140-160 | 45-47 |
| snapshot: draw | 102-110 | 122-128 | 124-126 |
| snapshot: storing the lists | 0 | 20-30 | 6-8 |
| collide | 108-117 | 140-146 | 120 |
| death | 11-13 | 18-20 | 18-19 |
| present | 17 | 15 | 15 |
| **total** | **~368** | **~590** | **~427** |

The three changes, made in copies of the program and not published:

1. `#[inline]` on every method of the query and the storage: physics 50 to 39 ms. The
   compiler's part is T-0523.
2. scan refilling the world's list (`clear`, then `push`) instead of returning a fresh one:
   145 to 45 ms. The query is as fast as Goose's; the whole difference was memory.
3. collide borrowing the units list instead of cloning it: 146 to 120 ms. The clone was
   Claude's mistake, not something the checker asked for; it compiles without it. Only the
   Dazzle version had one.

Before all this, at 6,000 units, the query itself looked each storage up three times per row;
rebuilding it as T-0436 rebuilt the benchmark's took Dazzle from 0.273 to 0.200 s. The first
version had been copied from `examples/ecs`, which had the slow shape (T-0519, fixed).

## Whose each cost was

| Cost | Whose | Task |
|---|---|---|
| A query over a pack looks each storage up twice unless restructured by hand | the language: a pack cannot keep a value per element | T-0520 (design) |
| `examples/ecs` taught the slow query | the repository | T-0519 (done) |
| Small generic methods not inlined unasked | the compiler | T-0523 |
| A world lent to a `parallel` block, and every list made for it, on the heap | the language's placement rule (spec §22.12) | T-0521 (design) |
| A big freed block in `main`'s region discarded and faulted back every frame | the runtime (suspected) | T-0522 |
| A fresh 2 MB `malloc` every frame, probably fresh pages from the OS each time | the heap; not confirmed | below |
| A fresh list returned each frame rather than one refilled | the program, though `let x = f()` in a `parallel` block invites it | T-0521, T-0522 would make it cheap |
| collide's clone | the program | none |
| None of it in a benchmark | the benchmarks | T-0524 |

## Why Goose was fast from the start

Not because its version was tuned; it was written the same way. Goose leaves fewer ways
to write the program, and the way that is left is the fast one:

- No heap: its lists are root structs that `main` makes and the systems clear and refill.
  Returning a fresh 2 MB list each frame is not something it lets a program write.
- No variadic generics: `query`, one per arity, written by hand, keeps each row in a local.
- No type erasure and no stored functions: the game names each storage, and `despawn` calls
  each `remove` directly, where Dazzle's (and Odin's) goes through ten function values that
  each look a storage up by type. That is likely most of the 14 ms expire and death lose to
  Goose (not measured apart), the price of registering components at run time, which Goose
  cannot do at all.
- No shared-memory threads: nothing is ever lent, so nothing moves to the heap. Its
  parallel mode copies components through queues and runs 2.3x slower than its serial one.

So part of the difference is that Goose does less, and part is that Dazzle lets the natural
code be the slow code. The second is what the tasks above are for: the program a user
writes first, from the README, should be the fast one.

## Still open

- **The heap side.** With the world on `Allocators::Global`, the list `scan` returns is a
  fresh `malloc` of about 2 MB each frame, even with `reserve`, and costs about 35 ms over
  200 frames that refilling a kept list does not. The suspect is the Windows heap serving
  blocks that size straight from `VirtualAlloc` and giving them back on `free`, so each frame
  faults in new pages. Count the page faults to confirm; then decide whether `dz`'s heap
  should keep large blocks for reuse, as the region stack keeps its pages.
- **draw**, about 15-20 ms: a `format!` `String` for each label, where Goose writes into a
  64-byte inline buffer. Whether `std` should have a string with inline capacity.
- **collide** still 10 ms over Goose's after the clone; not examined.
- None of the numbers above were checked in the generated assembly.

## Where the code is

| Piece | Location |
|---|---|
| The four versions, the spec and the harness | `langbench/ecs/` (`SPEC.md`, `RESULTS.md`, `run.py`), beside this checkout |
| The Dazzle version's query and world | `langbench/ecs/dazzle/ecs/src/query.dz`, `world.dz` |
| scan, draw, collide | `langbench/ecs/dazzle/src/main.dz` |
| The tasks with the detail | T-0519 to T-0524 |
