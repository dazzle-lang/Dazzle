---
id: T-1430
title: What the new reference checker finds is told as an error of dz check is
milestone: M22
status: done
kind: feature
area: diagnostics
filed: 2026-12-27
---

Each finding of the check over simple instructions (T-1394) had the place as the check numbers it, `(%0)*.m_all.m_data^[_]`. It has a message now, with the place by the name it has in the program,
the tie that says so where a field cannot be named (`t.names[*]@text`), where that ended, and what to write. The words are those of the check there is wherever the mistake is the same. A use inside another of
what ended at one place is told once.

Not wired to `dz check` yet: `DZ_STEPS_WORDS=1 dz check --steps <path>` prints them.

## Where the code is

| What | Where |
|---|---|
| what a finding is of, and its message | `crates/dz_flow/src/steps/ties/words.rs`: `Told`, `tell` |
| a place by its name in the program | the same, `spelled` and `tie_of` |
| the test, one of each kind | `crates/dz_flow/tests/steps.rs`: `what_each_finding_says` |
