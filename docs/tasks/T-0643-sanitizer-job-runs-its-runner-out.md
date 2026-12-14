---
id: T-0643
title: The sanitizer job runs its runner out of memory
milestone: none
status: done
kind: bug
area: testing
---

From T-0577 (a debug build's panic prints the stack, 2026-12-13) on, CI's `sanitizers` job
died partway through `every_program_is_clean_under_sanitizers`: "The runner has received a
shutdown signal", exit 143, twice in a row (`eea1191d`, `366ea0e9`). It was the runner
running out of memory, not a test failing.

**Why.** T-0577 gives every function of a debug build a frame whose address is taken, linked
on a thread-local list, and a store of the line at each statement. With full `-g` and
`-fno-sanitize-recover=all` together at `-O1`, clang 19 took **7.7 GB** to compile
`tests/run/formatting`'s `formatting.c` (126 KiB, a `main` of 1,500 lines and 556 line
stores), 2.0 GB without the trace and about 460 MiB with either flag left out; `regions`,
`hazards_arith` and others took 4 to 6 GB. Measured each alone: the build, not the program,
which ran in 17 MiB. Locally the test peaked 11 GB above where it started and a clang it ran
died. A runner has 16 GB and builds four at a time.

**Fixed (2026-12-14).** A report needs only each frame's file and line, so the AddressSanitizer
and UBSan builds take line tables, not full debug information: `-gline-tables-only` for
clang, `-g1` for GCC, which rejects the former (`asan_flags` in `crates/dz/tests/run.rs`, the
three tests that built with the flags written out). `formatting.c` then takes 324 MiB. All
five sanitizer tests pass locally in 236 s, where the corpus one had failed at 550 s, at a
peak 5.5 GB above the start with all five running.

Left alone: `tools/fuzz_ties.py` and the ThreadSanitizer runs keep `-g`. The fuzzer's
programs are small, and both TSan jobs passed after T-0577.

## Where the code is

| What | Where |
|---|---|
| The AddressSanitizer and UBSan flags of the run tests | `asan_flags` in `crates/dz/tests/run.rs` |
| The job | `sanitizers` in `.github/workflows/ci.yml` |
| What each debug function emits for the trace | `trace` in `crates/dz_c/src/lower.rs` (T-0577) |
