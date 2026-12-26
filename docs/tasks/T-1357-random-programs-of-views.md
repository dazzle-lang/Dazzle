---
id: T-1357
title: A generator of programs that keep a view in everything that can hold one
milestone: M22
status: done
kind: feature
area: tests
filed: 2026-12-25
---

The audit of references and views was made with 1966 generated programs, by scripts outside the repository. They found RV-11, 17, 22, 23, 24 and 25, none of which the older generators write.

## Built

`tools/fuzz_views.py`: four families of programs, each a way to keep a view, a way to carry it and a way to end what it is of. `--seed` and `--count` choose as many at random, `--count=0` all, `--only` a
family or programs by name, and `--work` where they are written. Every program must be refused by a code of the ownership check, but 17 that copy the number and not the view, which must run. What is accepted is built
with AddressSanitizer and run. The names say what is in one, `lr_cap` a list of references captured by a closure, so that a finding can be run again.

1919 programs: those of the audit's that were refused for being wrong in themselves (a `&mut` of a `&i32`, `for x in` of an array of lists) are left out, and the ones whose `sends` was refused are written so that it is taken.

## Where the code is

| What | Where |
|---|---|
| the programs | `HOLDERS`, `ROUTE`, `KILL`, `SOURCES`, `SINKS`, and `holder`, `across`, `stored`, `reach` in `tools/fuzz_views.py` |
| what is right | `VALID`, `RULES`, `verdict` there |
