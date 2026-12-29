---
id: T-1545
title: A build after an edit put a library's defaults on the heap
milestone: M12
status: done
kind: bug
area: cli
filed: 2026-12-29
---

After an edit, `dz build` decides where memory goes only for the modules that the edit reached, and takes the others' C from the last build (T-0291). But a module that is built writes some of another module's
code again in its own C: what a field left out is given, `queue: List<i32>` in `Bus{ n: 3 }`, and the same of a payload, a parameter or a constant. Nothing had been decided for those, and with
nothing decided a value goes to the heap. So a program built again after any edit could keep its lists on the heap where one built from nothing has them in a region: right, and slower, until the next whole build.

`DZ_INCREMENTAL=verify`, which the test of incremental builds uses, was there to say so. It placed every body first, "to build the whole program to compare with", and lowered the changed modules with that, so it never
built what a user builds. It places what a user's build does now, and only the build it compares with is placed whole.

**Found by** `tools/fuzz_incremental.py`, new: projects of several modules edited at random, each edit built in place and from nothing. Of its first projects of a program with such defaults, all failed at their first or
second edit. It writes no edits a person would not make, and none of the hand-written ones had looked at a plain build.

Now those bodies are placed in every build, whatever module they are in. And a body that is written though it was left out is noted, and the C is written again with everything placed, as is done for an instance that was
left out (T-1141): what is missed next time costs a build some milliseconds, and not its memory.

## Where the code is

| What | Where |
|---|---|
| Which bodies are written by other modules | `is_emitted_elsewhere`, `crates/dz_mono/src/lib.rs`; read in `crates/dz_driver/src/lib.rs` |
| What is noted, and the second time | `Placements::body_for_code` and `missed`, `crates/dz_flow/src/placement.rs`; the loop in `write`, `crates/dz/src/cbuild.rs` |
| The tests | `kept_library_instances`, `crates/dz/tests/incremental.rs`; `tools/fuzz_incremental.py` |
