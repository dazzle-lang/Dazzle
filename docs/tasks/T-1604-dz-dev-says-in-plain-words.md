---
id: T-1604
title: "`dz dev` says in plain words what it does not run"
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-31
---

Asked for a program it has no way to swap code in, `dz dev` built it all the same, and what was said came from the linker, or
from a file that was not there. Found while T-1596 was tried on odd projects; it was so before that too.

| Asked for | What was said | Now |
|---|---|---|
| `--target web` | `dz_rt.o is not a static library or an object` | "`dz dev` does not run a web page", and what does |
| `--profile` | `symbol 'dz_prof_at' is missing __declspec(dllimport)` | the same of a program that is profiled |
| a library | `cannot write ...code-1.dll` | the same of a library |
| `--backend cranelift` | nothing: it built through C | that it does not yet (T-1065) |

It says so before it builds anything, and `what_cannot_be_swapped_is_refused_before_it_is_built` (`crates/dz/tests/dev.rs`) asks for that.

## Where the code is

`not_run` in `crates/dz/src/dev.rs`.
