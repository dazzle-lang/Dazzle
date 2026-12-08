---
id: T-0482
title: Give region-stack pages back on macOS
milestone: M22
status: open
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

## Where the code is

| What | Where |
|---|---|
| The pages natives, per system | `crates/dz_c/src/runtime.rs` (`dz_native_pages_decommit`, `dz_native_pages_discard`, `dz_native_pages_commit`) |
| Who decommits and discards | `crates/dz_project/src/std/memory/scope_pool.dz` (`trim_stack`, `Drop`, the slots), `crates/dz_project/src/std/memory/scope_arena.dz` (`discard`) |
| The test that sees it | `tests/run/region_stack/native/memory.c` (`shows_pages_given_back`, `task_mib`) |
