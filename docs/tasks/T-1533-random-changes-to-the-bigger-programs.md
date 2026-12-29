---
id: T-1533
title: Change the benchmarks and examples at random too
milestone: M12
status: done
kind: feature
area: testing
filed: 2026-12-28
---

`tools/fuzz_mutate.py` changed the programs of `tests/run` alone, each one file and most of them short. With `--big` it takes the
benchmarks and the examples that need no C library: twenty programs, `roguelike_frames` of 39 files in two modules among them. The
change is in any file of theirs, each folder is copied to where it is in the repository, so the paths between them hold, and a program
with `unsafe` in it is not held to the sanitizer.

## Where the code is

| What | Where |
|---|---|
| Which programs, and what each is made of | `big_programs`, `with_dependencies`, `tools/fuzz_mutate.py` |
| One change, built and run | `case`, the same file |
