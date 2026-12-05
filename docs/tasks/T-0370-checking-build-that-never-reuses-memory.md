---
id: T-0370
title: A checking build that never reuses memory, so a read of released memory is caught
milestone: M22
status: open
kind: feature
area: ownership
---

**Why (the user's idea, 2026-12-05).** "On tests, never reuse memory, so we can detect use
after free." The sanitizer job (T-0132) sees only memory the C heap freed, and Dazzle reuses
memory on purpose in places the sanitizers cannot look into:

- **Regions** (spec §14.6). A scope's chunks go back to the thread's pool and the next
  region bumps through them again, so a value placed in a region that ends while something
  still reads it reads the next region's data, not freed memory. Placement is the compiler's
  choice, inferred, and the riskiest optimisation it makes; `tests/run/regions` and
  `transfers` catch a wrong one only when the reused bytes print wrongly. Memory tracking
  already overwrites what a region held with `0xDD` (`scope_arena.dz`), which garbles a read
  but does not stop it.
- **Containers that keep their array.** `clear()`, `pop`, `truncate`, `remove`: a view read
  past the new length reads what the program no longer holds, and runs clean
  (`docs/testing.md`, "Fuzzing the ties check", says so).
- **A union that changed variant**, and **a long `String` whose text moved** with it.

**What to build.** A checking build, on in the sanitizer job and under `dz test` when asked
(a flag, or `DZ_CHECK_MEMORY`; the spelling is not a language change):

1. A region never hands out memory twice: each chunk comes fresh from the C heap and goes
   back to it when the region ends, so AddressSanitizer quarantines it; the pool keeps
   nothing.
2. Memory given up without being freed is poisoned for the sanitizers,
   `__asan_poison_memory_region` under `__SANITIZE_ADDRESS__` or
   `__has_feature(address_sanitizer)`, and unpoisoned when it is handed out again: a
   region's bump memory at its end, a container's spare capacity after `clear`, `pop`,
   `truncate` and `remove`, a union's old payload when the variant changes, a moved-from
   value's husk.
3. Without the sanitizers, the same places are overwritten with `0xDD`, as memory tracking
   does a region, so a stale read is at least wrong rather than plausible.

The regular build changes in nothing: no cost where the check is off.

**Then** run `tools/fuzz_ties.py` with it on: the refused-only-by-ties programs it now runs
clean "while reading what the program no longer holds" should be flagged, which says which
refusals are needed. And look for the holes it finds: T-0238 (an override kills more than its
base promised) is one already, found by hand.

## Where the code is

| What | Where |
|---|---|
| Regions, their chunks and the pool | `crates/dz_project/src/std/memory/scope_arena.dz`, `scope_pool.dz` |
| Containers' lengths and capacity | `crates/dz_project/src/std/collections/list.dz`, `deque.dz`, `hash_map.dz`; `std/text/string.dz` |
| The runtime and how a build is configured | `crates/dz_c/src/runtime.rs`; `DZ_CFLAGS`, `DZ_REGIONS` in `crates/dz/src/toolchain.rs` |
| The sanitizer tests | `crates/dz/tests/run.rs`, `every_program_is_clean_under_sanitizers` |

**Done when** a program that reads a region's value after the region ends, a list's element
after `clear()`, and a union's old payload each draw a sanitizer report in the checking
build (three tests that deliberately do it, through `unsafe` or a compiler switch that
turns the check off, as `DZ_FUZZ_ALLOW` does), and the sanitizer job runs every `tests/run`
program with it on.
