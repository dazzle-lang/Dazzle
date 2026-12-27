---
id: T-1420
title: The new reference checker costs a small part of a build
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

The check over simple instructions (T-1394) will run in every `dz check` and build, and may cost at most 5% of a build of the largest example. It took 0.34 s over the 2199 bodies of
`examples/roguelike`, most of it copying types and states.

## The numbers

An ordinary release build, an i5-13500 on Windows, one fast core, the least of 9 runs (5 for the bench programs), in ms. "Before" is e80e822b.

| | lowering before | after | check before | after | both before | after |
|---|---|---|---|---|---|---|
| roguelike, its own bodies | 64.0 | 49.3 | 276.7 | 86.0 | 340.8 | 135.3 |
| `std`'s bodies there | 21.5 | 17.6 | 62.9 | 28.5 | 84.4 | 46.1 |
| the 19 bench programs, own | 54.4 | 41.7 | 355.9 | 106.1 | 410.3 | 147.8 |
| `std`'s bodies there, once a program | 396.2 | 349.3 | 1220.3 | 573.3 | 1616.5 | 924.8 |

What part of a debug `dz build` of roguelike that is, after a line of `save.dz` changed (what `--timings` gives as the total):

| the C compiler | the build | its own bodies | with `std`'s |
|---|---|---|---|
| clang | 5.19 s | 2.6% | 3.5% |
| the TCC that `dz` ships, the default | 2.04 s | **6.6%** | **8.9%** |

So 5% is met with clang and **not with TCC**, where it would be 0.10 s. Those builds still run the check that this one takes the place of, inside the 0.54 s of `ownership`; what goes with it was not measured.

With what came to the check beside this (what an `Rc` keeps, T-1413; defaults for each type, T-1404), and joined with it, the roguelike's own bodies took 766 ms before and 242 after, on a busier machine (median of 7 runs).

A block is walked 1.5 times on average, and was 2.5 times: 12322 walks of the 8426 blocks of roguelike's own bodies, and 21206 before; 58671 instructions walked, and 107595 before.

## What was done

The first two of these together made the check 1.8 times as fast, the next two 1.8 times again, and the signatures 1.4 times (builds with `opt-level = 1`, on a busy machine).

- **What a type says is worked out once for the whole program**, by its number (`known.rs`). Types are told apart more
  strictly than `==` does, which leaves out a function type's clauses and a parameter's bounds.
- A state's slots are a sorted list and not a tree; a union of two is one pass; an event passes over the views whose root is not its own.
- **Each block is walked once**, but for those of a loop: the graph is taken apart into its loops (Tarjan's), in an order where nothing leads back. What is wrong is said the last time a block is walked, so
  there is no second walk to say it, and a loop goes to its fixed point before anything after it is walked.
- **What names view that nothing says again is let go of** at the end of a block. Not of a name that is borrowed: a view may lead there from one way into a block and not from another.
- **The signature of a call is worked out once too**, and where each of its clauses goes, for the check and the lowering both.
- The lowering's maps from names are lists.

Not tried: leaving out the bodies that hold no reference. The 1453 of one block, of the 2199, were 11% of the check's time before and 17% after the first four of these, so it can give no more than a part of that.

What is left is spread thin: no function has more than 7% of its own, and the most of it is small lists made and dropped, and types copied by `Places::ty`.

## The findings are the same

`dz check --steps` over every corpus of `tools/steps_compare.py`, and with `--steps=std` over four, before and after: the errors as a user reads them (`DZ_STEPS_WORDS`) are the same to the byte. In the text
for whoever works on the check, three things follow the order of the walk and may differ: the numbers `?1` and `[type 4]`, and which of several findings at one place is told first. With those
written so that they do not, every finding is the same.

## Where the code is

| What | Where |
|---|---|
| what is kept of a type and of a call | `crates/dz_flow/src/steps/ties/known.rs`: `Known`, `Type`, `Call` |
| the walk, a loop to its fixed point, what is let go of | `steps/ties.rs`: `run`, `settle`, `forget_unread`, `Parts` |
| a state's slots | `steps/ties/state.rs`: `Slots` |
| what is asked of a place once | `steps/ties/place.rs`: `Kept` |
| the time of each part, and of each body with `DZ_STEPS_TIMES` | `crates/dz/src/check_steps.rs` |
| the tests | `known.rs`; `crates/dz_flow/tests/steps.rs`: `no_finding_depends_on_the_bodies_before` |
