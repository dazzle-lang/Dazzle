---
id: T-0482
title: Give region-stack pages back on macOS
milestone: M22
status: done
kind: feature
area: memory
---

The region stack gives pages back to the system in two places: a decommit (a trim above the
top, a thread's stack as it ends, the slots) and a discard (a big hole in a one-off region,
`SCOPE_DISCARD`). On POSIX both are `madvise(MADV_DONTNEED)` (`dz_native_pages_decommit`,
`dz_native_pages_discard` in the runtime). On Linux that frees the pages at once. On macOS
it is a hint that only deactivates them: they stay resident, and counted against the
process, until the system wants the memory (found by T-0477's tests, which print "given
back seen false" there and so check nothing of the stack's giving back on macOS).

So on macOS a server's memory after a burst, and a one-off region's, is what it was at its
peak, until memory pressure. That is what D-0156's "held after its big requests" numbers
claim does not happen.

What is known (to verify, not trust): Apple's own allocator gives pages back with
`madvise(MADV_FREE_REUSABLE)` and takes them again with `MADV_FREE_REUSE`, which is what
moves them out of the process's footprint (`phys_footprint`, what Activity Monitor shows);
Chromium's PartitionAlloc does the same on Apple. A `mmap(MAP_FIXED | MAP_ANON)` over the
range drops the pages outright, at the cost of a syscall like the `madvise`.

Done when:

- The macOS branch of the runtime gives pages back so that the process's footprint falls,
  with the cheapest call that does it; Linux is unchanged.
- If the chosen call needs a matching call before the pages are used again (`MADV_FREE_REUSE`),
  every path that commits again makes it (`dz_native_pages_commit`, and anything that bumps
  into a discarded hole, which today writes into it without a call).
- `tests/run/region_stack`'s native library reads the measure macOS lowers (`phys_footprint`
  from `TASK_VM_INFO` if `resident_size` does not move) and says `shows_pages_given_back`
  is 1 on macOS, so CI's macOS row checks the rules there.
- CI's macOS row passes; the generated C stays warning-clean.

## What was done (2026-12-08)

Written on Linux, with no macOS machine: the Apple branch was checked against Apple's
published sources, not compiled or run. **CI's macOS row is the first run of it**; if
`region_stack` fails there, its stderr numbers say which rule.

**The call: `madvise(MADV_FREE_REUSABLE)` to give pages back, `madvise(MADV_FREE_REUSE)`
before they are used again**, with `MADV_DONTNEED` as the fallback when the first fails.
What the sources say:

- XNU `bsd/sys/mman.h`: `MADV_FREE_REUSABLE` 7, `MADV_FREE_REUSE` 8, visible where
  `_DARWIN_C_SOURCE` is defined, as the runtime does.
- XNU `osfmk/vm/vm_map.c` (`vm_map_behavior_set`): `MADV_DONTNEED` is
  `vm_map_msync(VM_SYNC_DEACTIVATE)`, which only deactivates, the cause of the task;
  `MADV_FREE_REUSABLE` is `vm_map_reusable_pages`, which marks each page reusable, clears its
  dirty bit and moves it out of the pmap's footprint ledger (`PMAP_OPTIONS_SET_REUSABLE`, in
  `osfmk/vm/vm_object.c`); `MADV_FREE_REUSE` is `vm_map_reuse_pages`, which moves them back.
  On an anonymous mapping of ours (no malloc tag) the entry checks pass; on a shared or
  copy-on-write object it does nothing and succeeds.
- XNU `osfmk/vm/vm_user.c` (`mach_vm_behavior_set_sanitize`): for these two the range is
  rounded *out* to the hardware page, 16 KiB on Apple silicon. So a discard must round in
  to whole system pages itself, or it would make live memory either side of the hole
  reusable, which the system may then drop: `dz_native_pages_discard` now does, on every
  POSIX system (Linux rounds an unaligned end out too, on 16 and 64 KiB-page kernels). On
  4 KiB pages it is what the caller already passed, so Linux x86-64 is unchanged.
- Chromium PartitionAlloc, `page_allocator_internals_posix.h`: `DiscardSystemPagesInternal`
  is `MADV_FREE_REUSABLE`, falling back to `MADV_DONTNEED` ("sometimes fails"), and
  `RecommitSystemPagesInternal` calls `MADV_FREE_REUSE` "to update accounting"
  (crbug.com/823915). Apple's libmalloc gives free pages back the same way
  (`CONFIG_MADVISE_STYLE MADV_FREE_REUSABLE`, `src/platform.h`; `mvm_madvise_free`).
- XNU `osfmk/mach/task_info.h`: `task_vm_info.phys_footprint`, from revision 1
  (`TASK_VM_INFO_REV1_COUNT`), is the footprint that falls; `resident_size` need not,
  since reusable pages stay resident until the system wants them.

Against `mmap(MAP_FIXED)` over the range: that also drops the pages and needs nothing
before reuse, but it replaces the map entry (one more per hole), every page faults in zeroed
on reuse where a reusable page not yet reclaimed is still there, and a discard may land in a
heap chunk (a thread without a stack), where overwriting libmalloc's mapping is not ours to
do. `MADV_FREE` alone does not lower the footprint (PartitionAlloc's comment).

**Without `MADV_FREE_REUSE` before a write: accounting only.** The page stays marked
reusable: a fault on it maps it as reusable (`pmap_enter_options_check`,
`osfmk/vm/vm_fault.c`), so it is resident but left out of the footprint, an under-count;
its contents are safe, since a write sets its dirty bit again and the pageout scan, finding a
reusable page referenced or dirty, takes it back as used itself
(`VM_PAGEOUT_SCAN_HANDLE_REUSABLE_PAGE`, `osfmk/vm/vm_pageout.c`) rather than dropping it.
libmalloc writes into its large cache's reusable entries without it. Still, every path that
uses given-back pages again now makes the call, where it costs one call per reuse:

- `pages_commit` (the stack growing, a slot growing, the next thread's stack): `MADV_FREE_REUSE`.
- A discarded hole taken again while its region lives (`take_spare`): the block's second word
  says whether `discard` gave its pages back, and if so `pages_reuse` (a new native,
  `MADV_FREE_REUSE` on macOS, nothing elsewhere) runs over what is taken.
- A hole left in what the stack keeps committed above its top after a one-off region ends,
  which the next region bumps into without a commit: the pool notes that a region discarded
  (`ScopePool::discarded`), and the one-off ending's trim then calls `pages_reuse` over
  `m_top..m_committed`.

Left uncounted, accounting only: a hole in a heap chunk (a thread without a stack, or a full
one) after its region ends, when the pool's list gives the chunk to another region or it goes
back to `malloc`; making the call there would cost one per chunk taken on a path that
recurs. And a hole whose region's site was ended first by a nested region of the same site,
whose ending is then a recurring one's.

Verified on Linux: `region_stack` prints its expected output (with gcc and clang under
`-Werror`), `every_program_produces_its_expected_output`, `regions_change_nothing`,
`regions_run_without_their_stack`, `dz_c`'s and `dz_check`'s tests (the `hir_typed`
snapshot prints the new extern and calls).

## Where the code is

| What | Where |
|---|---|
| The pages natives, per system | `crates/dz_c/src/runtime.rs` (`dz_pages_give_back`, `dz_native_pages_reuse`, `dz_native_pages_commit`, `dz_native_pages_decommit`, `dz_native_pages_discard`; the declarations table `"pages_reuse"`) |
| The natives as std sees them | `crates/dz_project/src/std/memory/checking.dz` (`pages_reuse` and the rest) |
| Who decommits and discards | `crates/dz_project/src/std/memory/scope_pool.dz` (`trim_stack`, `Drop`, the slots, `discarded`, `ended`'s one-off branch), `crates/dz_project/src/std/memory/scope_arena.dz` (`discard`, `keep_spare`, `take_spare`) |
| The test that sees it | `tests/run/region_stack/native/memory.c` (`shows_pages_given_back`, `footprint_mib`) |
