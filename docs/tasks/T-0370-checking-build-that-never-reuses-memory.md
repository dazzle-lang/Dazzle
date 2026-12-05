---
id: T-0370
title: A checking build that never reuses memory, so a read of released memory is caught
milestone: M22
status: done
kind: feature
area: ownership
---

**Done (2026-12-05).** C built under AddressSanitizer checks by itself, with no switch: the
runtime's `dz_rt.h` sees the sanitizer and `std` asks `memory_checking()`, a constant folded
away in any other build (`-DDZ_CHECK_MEMORY=0` turns it off under the sanitizer). A region
then makes every allocation a block of its own from the C heap, freed with its value or at the
region's end, and keeps no chunk in the pool; an owner arena and `Allocators::Temp` keep
nothing over a reset. `List`, a long `String`, `Deque` and `HashMap` poison the room they gave
up, and unpoison it before writing there or copying the memory as it grows; a drop frees it
poisoned, so it still only frees and a region may skip it (T-0118).
`released_memory_is_caught_under_sanitizers` reads a region's list after the region ends, a
list's element after `clear()` and a long string's text after `truncate`, each drawing a
report, and clean with the check off; every `tests/run` program stays clean with it on, but
`region_arena`, which prints the arena's reuse and is compared with the check off. Left
out, and moved to T-0371 for the user's call: a union's old payload and a moved-from value's
bytes, which every whole copy of the value reads, so poisoning them reports good programs. Not
built either: item 3's `0xDD` fill of a container's room without the sanitizer, nor a `dz test`
flag, since a sanitizer build through `DZ_CFLAGS` is the switch. `tools/fuzz_ties.py`, seed
3, 400 cases: of the 129 programs refused only by the ties check, 84 are flagged when run
anyway with the check, against 63 without it, so 21 of the 64 refusals that looked needless
were needed. Of the 43 left, those read are kills that left the viewed memory live (a map
insert that did not grow, a `swap_remove` that moved another element over the view's) or
killed other memory, which no build can flag. No accepted program is flagged by the check. Its CI seed runs with it, in the `sanitizers` job.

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
| The switch: `DZ_CHECK_MEMORY` and the three natives, `static inline` | `crates/dz_c/src/runtime.rs` (`RT_H`, and `native_proto`) |
| `std`'s declarations of them | `crates/dz_project/src/std/memory/checking.dz` |
| Regions, arenas and the pool under the check | `crates/dz_project/src/std/memory/scope_arena.dz` (`is_large`, `grow`, `release`), `owner_arena.dz`, `temp_arena.dz`; `scope_pool.dz` is untouched |
| Containers' room poisoned (`hide…`/`show…`) | `crates/dz_project/src/std/collections/list.dz`, `extend.dz`, `deque.dz`, `hash_map.dz`; `std/text/string.dz` |
| Memory tracking's `0xDD` fill, which unpoisons first, and its scan for pointers, which skips poison | `crates/dz_project/src/std/memory/poison.dz`, `tracker.dz` (`scan`) |
| The tests | `crates/dz/tests/run.rs`, `released_memory_is_caught_under_sanitizers` and `every_program_is_clean_under_sanitizers` |

**Done when** a program that reads a region's value after the region ends, a list's element
after `clear()`, and a union's old payload each draw a sanitizer report in the checking
build (three tests that deliberately do it, through `unsafe` or a compiler switch that
turns the check off, as `DZ_FUZZ_ALLOW` does), and the sanitizer job runs every `tests/run`
program with it on.
