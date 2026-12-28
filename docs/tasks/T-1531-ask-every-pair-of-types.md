---
id: T-1531
title: Ask every pair of types what converts to what
milestone: M12
status: done
kind: bug
area: tests
filed: 2026-12-28
---

**What was missing.** The rules of what may be given for what are read in many places: an argument, a field, an `if`'s arm, a closure's
parameter. The tests held the pairs someone thought of. T-1519 and T-1524 were two rules wrong for a pair no test had.

**What was done.** `tools/fuzz_convert.py` puts a value of each type where each other is wanted, in twelve places and in an `as`, builds
what `dz check` accepts, runs it, and holds what it reads to what was written. It says as well where one place accepts a pair that
another refuses. As it is run by hand it asks all 124,609 pairs of 353 types, in about two minutes; `--deep` takes types up to three levels
deep at random, which CI does.

Of the compiler before T-1527 it finds 104 cases wrong and 172 pairs the places disagree on. Of this one none is wrong. The 75
pairs still apart are a view of a local, which cannot be returned and may be passed, and optionals of optionals.

## Where the code is

| What | Where |
|---|---|
| The tool | `tools/fuzz_convert.py` |
| Its step in CI | `.github/workflows/ci.yml`, beside the other fuzzers |
