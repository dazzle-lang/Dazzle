---
id: T-1518
title: A variant built by a call its struct has no constructor for is accepted
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

`Slot::Two(1, 2)`, where the variant carries a struct with no constructor, passed `dz check`, and the build failed with `DZ0801`: a call that found no constructor gave up without a word. It is `DZ0503` now, and says to write
`Slot::Two{ … }`. Found by `tools/fuzz_mutate.py --check-only`, seed 216006, the one of 20,000 changed programs that `DZ0804` (T-1517) had anything to say of.

## Where the code is

| What | Where |
|---|---|
| `variant_from_call` | `crates/dz_check/src/check/calls.rs` |
| the test | `tests/errors/variant_called_without_a_constructor.dz` |
