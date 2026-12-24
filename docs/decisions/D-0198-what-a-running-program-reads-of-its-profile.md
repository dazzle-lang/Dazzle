---
id: D-0198
title: What a running program reads of its own profile
status: open
---

**Open: the user has not confirmed the names yet.** The user settled `Profile::now()`, the
difference of two readings, `Profile::zone("physics")` and that a running program reads the
tables the report prints (T-0442, 2026-12-06 and 2026-12-09). What T-0512 chose, to build it:

- `Profile`'s fields: `time`, `heap_allocations`, `heap_bytes`, `region_allocations`,
  `region_bytes`, `held`, `most_held`. The counts are `i64`, so `held` may go down between two
  readings.
- **A zone ends where its value is dropped**, `let _physics = Profile::zone("physics")`, as a
  `MutexGuard` lets go. The other way is a closure or a macro around the code, which puts a
  level of nesting around it and cannot be left with `return`.
- **The tables are one call, `Profile::tables()`**, a `ProfileTables` of five lists
  (`functions`, `lines`, `regions`, `zones`, `drops`), and `now.since(&earlier)` is a method, not `-`,
  since it builds lists. One call for each table would read them at different moments.
- The rows are plain structs with public fields: `ProfileFunction`, `ProfileLine`,
  `ProfileRegion`, `ProfileZoneRow`, `ProfileDrops`. Their times are `own_time`, `total_time` and
  `longest_time`, since `own` is a keyword.
- Waits and threads (T-0515) are in the report at the end alone.
