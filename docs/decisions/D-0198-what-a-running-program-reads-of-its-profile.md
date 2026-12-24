---
id: D-0198
title: What a running program reads of its own profile
status: decided
---

**Decided by the user, 2026-12-24.** They had settled `Profile::now()`, the difference of two
readings, zones that the program names, and that a running program reads the tables the report prints
(T-0442, 2026-12-06 and 2026-12-09). They confirmed the rest as T-0512 built it, but for zones:

- `Profile`'s fields: `time`, `heap_allocations`, `heap_bytes`, `region_allocations`,
  `region_bytes`, `held`, `most_held`. The counts are `i64`, so `held` may go down between two
  readings.
- **A zone is a block**, `#profile("physics") { … }`: it reads better, and says where the zone ends.
  It is a statement and not a value, what the block declares is the block's own, and every way out
  of a block ends it. With the profiler off it is the plain block: no code, no cost, the same moves,
  drops and placements.
- **The tables are one call, `Profile::tables()`**, a `ProfileTables` of five lists
  (`functions`, `lines`, `regions`, `zones`, `drops`), and `now.since(&earlier)` is a method, not `-`,
  since it builds lists. One call for each table would read them at different moments.
- The rows are plain structs with public fields: `ProfileFunction`, `ProfileLine`,
  `ProfileRegion`, `ProfileZoneRow`, `ProfileDrops`. Their times are `own_time`, `total_time` and
  `longest_time`, since `own` is a keyword.
- Waits and threads (T-0515) are in the report at the end alone.

**How it is built** (an implementation choice, not the language's): `#profile` is the compiler's own,
read as a statement beside `#if`, and its name is reserved as the other intrinsics' are. No rule for
macros changes (§12, D-0009). The checker makes a guard the block's first local, of a type private
to `std` that no program can name, and its drop ends the zone.

**What was not done:**

- **A guard that the program holds**, `let _physics = Profile::zone("physics")`, which ends where its
  value is dropped, as a `MutexGuard` lets go. T-0512 built it so first. Where it ends is said
  nowhere, `let _ =` ends it at once, and returned from a function or sent to another thread it ends
  after what it began in, which no timeline draws well.
- **A closure around the code**, which `return` and `break` do not leave.
- **Wider rules for macros**, so that `std` declares `#profile(name) { … }` in Dazzle: a `stmt`
  macro written with `#`, and one that takes a bracketed group and then a block. Today such a macro
  is `profile! { "physics", … }`, one bracketed group, and it cannot be kept from the program that
  its guard is a type. That is a change to every program's macros, for one use.
