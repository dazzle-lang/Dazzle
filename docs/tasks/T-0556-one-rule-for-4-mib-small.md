---
id: T-0556
title: One rule for the 4 MiB of small pages, and the allocator's unnamed numbers named
milestone: M22
status: open
kind: feature
area: memory
---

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
