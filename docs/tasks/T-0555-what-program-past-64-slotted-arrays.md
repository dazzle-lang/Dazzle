---
id: T-0555
title: What a program past 64 slotted arrays or 512 recurring region sites gets
milestone: M22
status: open
kind: feature
area: memory
---

Found by T-0554's review (2026-12-10). Two of the region allocator's limits are cliffs, not
slopes: past them a program gets exactly what the limit was sized to avoid, and nothing in the
suite comes near either.

- **`SCOPE_SLOTS`, 64** (`m_slot_held` is a `u64`). An array past `SCOPE_BIG` that finds every
  slot held moves into its region's chunks, doubling by bumping and leaving holes: T-0522's
  ECS grew 3 MB a frame to a 604 MiB commit that way with 8 slots. A world of more than
  twenty storages, three arrays each past 64 KiB, would meet it. With 8 slots, `ecs_frames
  fresh alone` went from 10.2 to 45.2 MiB (T-0554).
- **`SCOPE_SITES`, 512, with 8 probes.** A recurring site that finds its eight slots taken
  pushes one out, and that site's next ending is a first: it trims, gives its memory back,
  and faults it in again next frame. T-0490 measured 612,155 faults against 6,898 for two
  sites pushing each other out. A program with hundreds of recurring regions, a big game's
  systems, could meet it.

**To do.** Write a program for each that goes past the limit, as `tests/run/region_stack`'s
rules are written: 80 arrays past 64 KiB held at once with a list rebuilt every frame, and
600 recurring sites. Measure what it holds and faults, regions on and off. If either is much
worse than the heap, make the fall past the limit gentle: for slots, a 65th array could take
the heap (as the shared region's big blocks do) rather than its region's chunks; for sites,
evict the site that has not ended longest, not the one in the slot. A pinned line for each in
`region_stack` once decided. The design of the fix is the user's call if it changes what a
region holds; a fallback to the heap for the 65th array is within D-0156's rules.

## Where the code is

| Piece | Location |
|---|---|
| Slots, taken and given | `crates/dz_project/src/std/memory/scope_pool.dz`: `take_slot`, `give_slot`, `m_slot_held` |
| What an array does with no slot | `scope_arena.dz`: `realloc` |
| The site table | `scope_pool.dz`: `ended`, `seen`, `m_sites`, `SCOPE_SITES`, `SCOPE_SITE_PROBES` |
| The rules' tests | `tests/run/region_stack/src/main.dz` |
