---
id: T-0444
title: Jobs with dependencies handed to the pool
milestone: M19
status: open
kind: design
area: concurrency
---

**Parked (the user, 2026-12-06) until a program needs it.** What T-0011 left of the job
system: jobs a program hands the pool of workers itself, each starting when the jobs it
depends on have finished, beyond what a `parallel { … }` block and a `parallel for` express.
Today a frame's systems run as `parallel` blocks one after another, which covers a graph
that falls into layers. Not designed; whether it is `std`'s or a library's is the user's
call (T-0011's item 4, D-0096).

| Where the code is | |
|---|---|
| The pool of workers | `crates/dz_c/src/runtime.rs` (`dz_pool_*`, `dz_native_parallel_run`) |
| `parallel { … }` | spec §22.3; T-0011's "Where the code is" table |
