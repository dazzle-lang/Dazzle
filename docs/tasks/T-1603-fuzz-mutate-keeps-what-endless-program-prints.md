---
id: T-1603
title: "`fuzz_mutate.py` keeps all that an endless program prints"
milestone: none
status: done
kind: bug
area: testing
filed: 2026-12-31
---

Since `json` added programs to `tests/run`, seed 27 makes `temporary_with_a_drop` go round 4294967296 times rather than 10, and
print each time: 4.6 GB in the ten seconds it is given, on Windows. The tool kept all of it in memory. On 2026-12-31 CI's
`sanitizers` job was lost in this step ("the hosted runner lost communication with the server"), and the run before it said "check
takes long" of seed 182, a check that takes 0.1 s here. That both come from this is the likely cause, not a proven one: the lost
machine left no log. If a check is slow there again, look for a hang of the checker's threads, `crates/dz_check/src/threads.rs`.

A program that has printed 64 MiB is now stopped and counted as endless.

| What | Where |
|---|---|
| Running a command | `run` in `tools/fuzz_mutate.py`, which `fuzz_incremental.py` uses too |
