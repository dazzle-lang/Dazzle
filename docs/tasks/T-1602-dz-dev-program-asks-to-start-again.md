---
id: T-1602
title: "`dz dev` says a program ended where it asked to be started again"
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-31
---

Where new code does not fit the state, the program writes `again` in `build/dev/answer` and ends with 86, and `dz dev` starts it
again. `dz dev` read the answer, found nothing yet, and only then asked whether the program had ended. One that wrote and ended
between the two was taken for one that had said nothing: "the program ended with 86", and it was not started again.

CI's Linux run of `f92c9ad4` met it in `what_an_earlier_version_or_a_thread_still_has_is_never_taken_for_another_type`. A wait of
300 ms put between the two makes five of `dz --test dev`'s thirteen tests fail with the same words, and none once `dz dev` asks
whether the program has ended before it reads.

| What | Where |
|---|---|
| Reading the answer | `Session::answer` in `crates/dz/src/dev.rs` |
| Writing it | `dz_hot_say`, `dz_hot_between` in `crates/dz_c/src/runtime/swap.c` |
