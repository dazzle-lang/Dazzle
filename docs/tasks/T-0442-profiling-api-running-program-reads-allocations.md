---
id: T-0442
title: 'A profiling API a running program reads: allocations, memory, drops, zones'
milestone: M14
status: open
kind: feature
area: tooling
---

**Asked for by the user on 2026-12-06**: an API a game or an engine reads while it runs, to
draw its own graphs (with ImGui, say): whether it is allocating and how much, memory in use
and its spikes, CPU time, and whether some drop is costly. `dz placements` says where memory
goes at compile time; nothing says what a running program does with it. `--track-memory`
counts allocations and finds leaks and double frees, but only reports at exit.

**What it is.** Running totals in `std`, which the program reads when it likes. `std` has
no idea of a frame (see the rule against domain concepts in `dz` and `std`): the program
takes two readings and subtracts.

```dz
let before = Profile::now()
update(&mut world)
let spent = Profile::now() - before
graph.push(spent.heap_bytes)
```

- **allocations**: count and bytes, heap against regions, in total and per allocation site
  (the site `dz placements` names, so a spike points at a line and its reason);
- **memory**: resident memory, heap bytes in use, region bytes in use, and the peaks;
- **drops**: time spent dropping, per type;
- **zones**: the program's own named zones, `Profile::zone("physics")`, for CPU time per
  system, on every thread.

Off, it costs nothing: a build flag turns the counting on, and `Profile::now()` then reads
zeros. A report at exit and a trace an outside viewer reads (Tracy, Chrome's) can come later,
built on the same counters.

**To settle while designing** (the user's): the names, the flag, and how per-thread counts
are merged (the allocator already counts per thread for `--track-memory`).

| Where the code is | |
|---|---|
| The memory tracker `--track-memory` uses | `crates/dz_project/src/std/memory/tracker.dz` |
| What placement decided, per site | `dz placements`, `crates/dz/src/main.rs`; `crates/dz_flow/src/placement.rs` |

**Scope, settled with the user on 2026-12-06 (T-0445):** first what `std` can do behind its own flag, `std::PROFILE`, the compiler unaware: allocation counts and bytes (heap against regions), memory in use and peaks, named zones. Time spent dropping per type, and allocations charged to the program's line rather than `std`'s, need the compiler to emit more; they come later, as a profile key, if the zones are not enough (a slow drop already shows in its zone's time).
