---
id: T-1440
title: What a run does to a handle's value lowers each body once more
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

What an `Rc` keeps ends by what other bodies do, so the check over simple instructions (T-1394) reads them (T-1413): where each handle was made, `births::find`, and what running something does, `Program::does`. The first body
of the roguelike that asks, `Actor::init`, took 47 of the 212 ms that all of them take.

A profile of the two, each about a quarter of the check:

- **`births::find` lowers every body of the program, and was 84% that.** Each was then lowered once more for its own check, and a third time where a run reaches it.
- **`Program::does` walked the same runs again for each question.** It kept only the answers asked of it. A third of its time was lowering, and a fifth writing the text that a run is known by.

What is done:

- **A body lowered for either is kept, and its own check takes it.** By the body itself, not by its owner: a trait's default as one type takes it (T-1404) has the owner of the trait's and other types.
- **What a run runs is kept with it**, each with its text, so what one question walked the next does not work out again.

| Roguelike's own bodies, median of 21, i5-13500 at 20% load | ms |
|---|---|
| before | 215 |
| each body lowered once | 174 |
| and what each run runs kept | 160 |

**A program with no handle pays nothing, and keeps nothing**: both are asked only where a value is opened whose type is an `Rc`, a `Weak` or a parameter that may be one (`Walk::opened`). Of the 19 programs of `tests/bench_programs` one has an `Rc`, `roguelike_frames`, by the roguelike it is made of: 164 ms, and
121 now. The other 18 take what they took, and a profile of two of them, `ecs` and `json`, is never in either.

A whole `dz check` of the roguelike takes 1.32 s, and took 1.40 s (medians of 9; the least of each, 1.27 and 1.28 s, are nearly the same); its peak is 276 MiB, and was 273.

**Not done: leaving out the bodies that can free nothing through a handle.** Which those are is what `does` finds, for a body with no handle in it runs others by calls, drops, `clone`, defaults and function values. What is left
of `births::find` is lowering bodies that are lowered anyway.

## The findings are the same

`dz check --steps` says the same as before, byte for byte, the text for whoever works on it too: 13219 programs, 26505 findings, those of `tools/steps_compare.py`'s corpora and of `tests/steps`, and `std`'s own bodies for the
examples, the benchmarks and two more.

## Where the code is

| What | Where |
|---|---|
| the bodies kept | `crates/dz_flow/src/steps/ties/program.rs`: `Program::lowered` and `keep_lowered` |
| what a run runs, kept | the same file: `One`, `known_one` |
| who asks for them | `steps/ties.rs`: `check_body`; `steps/ties/births.rs`: `find`; `Program::node` |
| the time of each body | `dz check --steps` with `DZ_STEPS_TIMES`: `crates/dz/src/check_steps.rs` |
