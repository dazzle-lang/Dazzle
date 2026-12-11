---
id: T-0556
title: One rule for the 4 MiB of small pages, and the allocator's unnamed numbers named
milestone: M22
status: done
kind: feature
area: memory
---

**Done on 2026-12-11.** `SCOPE_SMALL_PAGES` (4 MiB) in `scope_pool.dz` is the one rule: `has_stack`
calls `pages_small` on the stack as it reserves it, `grow_slot` on a slot before its first
commit, and `dz_pages_map` no longer calls `madvise`. The decay's seven eighths is
`SCOPE_DECAY_EIGHTHS`, `grow_slot`'s quarter `SCOPE_SLOT_GROWTH`, and `slot_start` reads
`SCOPE_SLOT_STAGGER_MAX`. No behaviour changed. `tools/bench_ab.py`, the last commit against
this, five runs a side, Linux, marked nothing: memory and faults the same on every row, so the
stack's small pages still apply (`nbody` 2.1 and 2.2 MiB, where it is 3.9 without them):

Before: HEAD (2ecc982c7). After: target/release/dz. clang, --release, median of 5 runs a side, alternating; load 1.91 at the end.

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | changed |
|---|---|---|---|---|---|---|---|---|
| astar | 302.9 | 304.9 | 1.007x | 9.6 | 9.7 | 4390 | 4391 |  |
| ecs | 124.6 | 125.0 | 1.003x | 2.0 | 2.0 | 135 | 136 |  |
| ecs_frames | 224.7 | 222.5 | 0.990x | 10.9 | 11.0 | 2537 | 2537 |  |
| ecs_frames fresh alone | 225.5 | 226.0 | 1.002x | 10.2 | 10.2 | 2292 | 2289 |  |
| ecs_frames kept lent | 228.9 | 216.5 | 0.946x | 9.6 | 9.7 | 2163 | 2164 |  |
| ecs_frames kept alone | 221.8 | 220.5 | 0.994x | 9.1 | 9.0 | 1997 | 1996 |  |
| ecs_frames fresh buffered | 226.1 | 225.9 | 0.999x | 11.7 | 11.7 | 3248 | 3249 |  |
| ecs_frames kept buffered | 222.8 | 221.6 | 0.995x | 10.4 | 10.6 | 2345 | 2346 |  |
| expr | 92.6 | 92.1 | 0.994x | 86.5 | 86.5 | 3255 | 3258 |  |
| frame | 187.4 | 187.4 | 1.000x | 2.8 | 2.7 | 397 | 396 |  |
| frame_systems | 3129.6 | 3130.9 | 1.000x | 21.2 | 21.2 | 6781 | 6781 |  |
| frame_temps | 225.3 | 224.2 | 0.995x | 5.5 | 5.5 | 1920 | 1920 |  |
| generics | 476.7 | 477.4 | 1.001x | 15.6 | 15.7 | 2160 | 2159 |  |
| json | 129.4 | 128.2 | 0.991x | 151.0 | 151.2 | 5596 | 5596 |  |
| load_once | 70.1 | 68.3 | 0.973x | 125.6 | 125.7 | 4740 | 4613 |  |
| nbody | 255.0 | 259.3 | 1.017x | 2.1 | 2.2 | 256 | 246 |  |
| parse_then_build | 176.3 | 176.0 | 0.998x | 171.8 | 172.1 | 35862 | 35957 |  |
| raytrace | 468.0 | 466.9 | 0.998x | 3.2 | 3.2 | 480 | 479 |  |
| short_threads | 372.1 | 377.5 | 1.014x | 1.9 | 1.8 | 109 | 109 |  |
| words | 111.8 | 111.1 | 0.993x | 27.7 | 27.8 | 2267 | 2265 |  |

Found by T-0554's review (2026-12-10). No behaviour changes; each is a rule written where
the next person to change it will not see it.

- **The 4 MiB of small pages is written twice.** `dz_pages_map` in
  `crates/dz_c/src/runtime.rs` gives every reservation's first 4 MiB small pages (T-0476), and
  `SCOPE_SLOT_SMALL` in `scope_pool.dz` gives each slot's the same (T-0551). Make it one: the
  pool calls `pages_small(m_base, SCOPE_SMALL_PAGES)` after reserving the stack, as
  `grow_slot` does for a slot, and `dz_pages_map` stops calling `madvise`. A kept reservation
  keeps the setting. Check with `tools/bench_ab.py` that nothing moves; `nbody` is 2.2 MiB
  with the prefix, 3.9 without, on Linux with transparent huge pages `always`.
- **The decay's seven eighths** (`ended`: `m_high * 8 >= m_stack_peak * 7`) gets a name and
  its reason, as `SCOPE_DECAY` has.
- **`grow_slot`'s quarter** (`had + had / 4`) gets a name; its reason is in the comment above
  it (T-0522).
- **`slot_start`'s `% 4096`** is `SCOPE_SLOT_STAGGER_MAX`, which is declared and unused there.

Touches std, so the whole suite runs and `dz_check`'s `hir_typed` snapshot changes.

## Where the code is

| Piece | Location |
|---|---|
| A reservation's small pages | `crates/dz_c/src/runtime.rs`: `dz_pages_map` |
| A slot's | `crates/dz_project/src/std/memory/scope_pool.dz`: `grow_slot`, `SCOPE_SLOT_SMALL` |
| Where the stack is reserved | `scope_pool.dz`: `has_stack` |
| The decay | `scope_pool.dz`: `ended` |
| The stagger | `scope_pool.dz`: `slot_start` |
