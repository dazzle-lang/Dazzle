---
id: T-0371
title: The checking build for a union's old payload and a moved-from value's bytes
milestone: M22
status: open
kind: feature
area: ownership
---

**Decided, 2026-12-05, by the user: option 2**, "much more lightweight". On a variant change
the old payload's bytes the new one does not cover are filled with `0xDD`, and so is a
moved-from value's, in the checking build and under `--track-memory` only; a regular build
is unchanged, and a correct program never reads those bytes, so it behaves the same in every
build. Options 1 and 3 below are kept as the record of what was weighed.


**What is missing.** T-0370's checking build catches a read of memory Dazzle released
without freeing it in regions, arenas and containers' spare room, but not two of the places
its task named:

- **A union's old payload after the union changes variant.** A view into `Circle`'s radius,
  read after `shape = Shape::Dot`, reads the bytes the union still holds.
- **A moved-from value's bytes.** A local moved out of keeps its bytes in its C variable.

Both are memory the value still owns, not memory given up: the C struct of a union holds
every variant's payload in one C `union`, and every copy of the value (an assignment, an
argument, a `List`'s `memcpy` of its elements when it grows, `append`, `insert`) copies all
of it. Poisoning the old payload's bytes for AddressSanitizer, as the containers' room is,
would draw a report from the next whole copy of a perfectly good value: clang turns the copy
into `__asan_memcpy`, or into loads that cover the poisoned bytes, and both are checked. So
the obvious build is wrong, and a right one changes code generation.

**The options.**

1. **Copy a union by its live variant in the checking build.** `dz_c` copies a union value
   through a helper that writes the tag and the live variant's payload only, and a container
   moving elements as bytes (D-0105) moves a union element through it too, so poisoned bytes
   are never copied. Then a variant change poisons what the old payload held past the new
   one's, and a copy unpoisons the destination's live payload. Catches a read of the old
   payload's bytes the new variant does not cover; a read of bytes it does cover still reads
   the new payload, which no sanitizer can tell from a good read.
2. **Overwrite instead of poison.** On a variant change, fill the old payload's bytes the new
   one does not cover with `0xDD`, as memory tracking does a region (T-0131), in the checking
   build and under `--track-memory`. No report, but a stale read is wrong rather than
   plausible, and UBSan reports a `bool` or an enum read as `0xDD`. Cheap, and no false
   reports.
3. **Leave both out**: the ties check's tests in `tests/flow` are the evidence for them, and
   `tools/fuzz_ties.py`'s refused cases of these shapes stay unflagged.

A moved-from local is the same question for a struct; under option 1 its bytes could be
poisoned at the move and unpoisoned when it is assigned again, which `dz_c` knows from the
drop flags it already keeps.

**Done when** the chosen option is built, and a program that reads a union's old payload
through a raw pointer after a variant change draws a report (option 1) or reads `0xDD`
(option 2), added beside `released_memory_is_caught_under_sanitizers` in
`crates/dz/tests/run.rs`; and every `tests/run` program stays clean under the sanitizers.

## Where the code is

| What | Where |
|---|---|
| A union's C layout: a tag and a C `union` of every variant's payload | `crates/dz_c/src/types.rs`, the `ItemSig::Union` arm of `define` |
| A variant change: the old value dropped, the tag and payload stored | `crates/dz_c/src/lower.rs`, `assign` and `union_stores` |
| The checking build's switch and poison calls | `crates/dz_c/src/runtime.rs` (`DZ_CHECK_MEMORY`, `dz_native_memory_poison`); `crates/dz_project/src/std/memory/checking.dz` |
| The tests that read released memory | `crates/dz/tests/run.rs`, `released_memory_is_caught_under_sanitizers` |
