# The region stack's last changes, on Windows (2026-12-08, evening)

T-0480: the region stack as `master` has it, after the seven changes T-0480 lists, measured
against 0.4 on the machine that measured the morning's `stack`
(`windows-stack-2026-12-08.md`). `now` is `master` at bfca0e4e, built with `cargo build
--release -p dz`. `v040` (tag `v0.4.0`, 7956ebce) is the binary built on 2026-12-07, not
rebuilt. Both print `dz 0.4.0`. The tools and programs are `master`'s. Everything ran with
`cl` only, one step after another, with nothing else running: steps 2 and 3 from 18:40 to
18:54, then json's profile from 18:54 to 19:01.

- CPU: Intel64 Family 6 Model 158 Stepping 9, GenuineIntel (8 threads), an i7-7700
- OS: Windows-10-10.0.19045-SP0
- `cl`: Microsoft (R) C/C++ Optimizing Compiler Version 19.51.36257 for x64 (Visual Studio
  18). `cl` has no `--version`, so this is its banner. `bench_memory.py`'s own machine
  line shows cl's usage line instead.

## The commands

In a Developer environment (`vcvars64.bat`), from the checkout:

    $env:DZ_CC = "cl"; C:/dz/now/dz.exe run tests/run/region_stack
    $env:DZ_CC = "cl"; C:/dz/now/dz.exe run tests/run/foreign_thread_regions
    python tools/bench_memory.py --cc cl --runs 5 --build now=C:/dz/now/dz.exe --build v040=C:/dz/v040/dz.exe --markdown C:/dz/out/memory.md
    python tools/bench_frame_systems.py --cc cl --runs 7 --each --build now=C:/dz/now/dz.exe --build v040=C:/dz/v040/dz.exe --markdown C:/dz/out/systems.md
    python tools/bench_server.py --cc cl --runs 3 --build now=C:/dz/now/dz.exe --build v040=C:/dz/v040/dz.exe --markdown C:/dz/out/server.md

## The run tests

Both print exactly their `expected.txt`. Their stderr:

`region_stack`:

    compiling memory (1 file)
    on the stack true, with slots true, given back seen true
    one-off: held 65 MiB, then 0 MiB
    every frame: the first ends at 0 MiB of 65
    every frame: the 2nd to 20th endings at least 0 MiB from the peak
    decay: peak 65 MiB, after 15 65, after 16 0
    slotted: moved at 16 pages, to a capacity of 30
    slotted: 1 moves past 64 KiB
    map of 2097152 slots: holds 35 MiB, its table 34 MiB
    map of 2097152 slots: holds 64 MiB, its table 34 MiB

`foreign_thread_regions`:

    compiling threads (1 file)
    held while running 16385 MiB
    after 1,208 threads, 16384 MiB more address space than at the start

(The morning's `stack` printed `held while running 65537 MiB`: its stack was 64 GiB, which
change 7 made 16.)

## Memory, program by program (`bench_memory.py`)

| Program | Build | Run | / heap | Peak | Page faults |
|---|---|---:|---:|---:|---:|
| frame_systems | heap | 6.656 s | 1.00 | 19.5 MiB | 876496 |
| frame_systems | now | 5.609 s | 0.84 | 23.5 MiB | 11644 |
| frame_systems | v040 | 6.511 s | 0.98 | 19.3 MiB | 820564 |
| frame_temps | heap | 1.429 s | 1.00 | 10.0 MiB | 889593 |
| frame_temps | now | 0.468 s | 0.33 | 9.1 MiB | 3286 |
| frame_temps | v040 | 1.437 s | 1.01 | 10.0 MiB | 889686 |
| astar | heap | 0.555 s | 1.00 | 10.4 MiB | 41201 |
| astar | now | 0.495 s | 0.89 | 12.3 MiB | 8254 |
| astar | v040 | 0.554 s | 1.00 | 10.1 MiB | 41406 |
| words | heap | 0.290 s | 1.00 | 32.7 MiB | 14782 |
| words | now | 0.295 s | 1.02 | 32.7 MiB | 10722 |
| words | v040 | 0.282 s | 0.97 | 32.7 MiB | 14852 |
| expr | heap | 0.337 s | 1.00 | 110.6 MiB | 49878 |
| expr | now | 0.237 s | 0.70 | 88.4 MiB | 23341 |
| expr | v040 | 0.241 s | 0.71 | 110.5 MiB | 49885 |
| json | heap | 0.398 s | 1.00 | 169.2 MiB | 58500 |
| json | now | 0.334 s | 0.84 | 169.6 MiB | 43696 |
| json | v040 | 0.304 s | 0.76 | 172.8 MiB | 60160 |
| generics | heap | 0.891 s | 1.00 | 18.2 MiB | 17411 |
| generics | now | 0.871 s | 0.98 | 19.2 MiB | 6134 |
| generics | v040 | 0.897 s | 1.01 | 17.8 MiB | 17634 |
| load_once | heap | 0.193 s | 1.00 | 133.9 MiB | 129491 |
| load_once | now | 0.186 s | 0.96 | 134.1 MiB | 96914 |
| load_once | v040 | 0.197 s | 1.02 | 134.0 MiB | 129494 |
| parse_then_build | heap | 0.980 s | 1.00 | 211.6 MiB | 139878 |
| parse_then_build | now | 0.703 s | 0.72 | 211.4 MiB | 115822 |
| parse_then_build | v040 | 0.663 s | 0.68 | 325.5 MiB | 131959 |
| raytrace | heap | 1.074 s | 1.00 | 6.4 MiB | 1818 |
| raytrace | now | 1.062 s | 0.99 | 6.5 MiB | 1830 |
| raytrace | v040 | 1.059 s | 0.99 | 6.5 MiB | 1816 |
| nbody | heap | 0.851 s | 1.00 | 5.3 MiB | 1521 |
| nbody | now | 0.866 s | 1.02 | 5.5 MiB | 1568 |
| nbody | v040 | 0.813 s | 0.96 | 5.4 MiB | 1526 |
| ecs | heap | 0.579 s | 1.00 | 5.4 MiB | 1467 |
| ecs | now | 0.577 s | 1.00 | 5.5 MiB | 1495 |
| ecs | v040 | 0.574 s | 0.99 | 5.4 MiB | 1479 |
| short_threads | heap | 2.430 s | 1.00 | 5.5 MiB | 92108 |
| short_threads | now | 2.794 s | 1.15 | 5.5 MiB | 92156 |
| short_threads | v040 | 2.416 s | 0.99 | 5.3 MiB | 97021 |

Median of 5 runs after one untimed run, alternating; peak is the largest. `heap` is the
first build's `dz` (`now`) with `DZ_REGIONS=0`.

## frame_systems, every frame (`bench_frame_systems.py --each`)

| Compiler | Build | Frame p50 | Frame p99 | Slowest frame | Run | Peak | Page faults |
|---|---|---:|---:|---:|---:|---:|---:|
| cl | heap | 11.47 ms | 65.83 ms | 73.65 ms | 12.806 s | 19.8 MiB | 1,672,436 |
| cl | now | 9.36 ms | 57.29 ms | 60.72 ms | 10.807 s | 23.5 MiB | 14,290 |
| cl | v040 | 11.07 ms | 62.84 ms | 70.22 ms | 12.335 s | 19.4 MiB | 1,570,728 |

| Compiler | Build | Frames | How many a run | p50 ms | p90 ms | p99 ms | Slowest ms | Runs' own p99, ms |
|---|---|---|---:|---:|---:|---:|---:|---|
| cl | heap | spike | 175 | 43.89 | 62.01 | 69.89 | 124.69 | 64.80–74.17 |
| cl | heap | quiet | 425 | 10.50 | 13.50 | 18.30 | 40.75 | 16.58–18.78 |
| cl | now | spike | 175 | 38.93 | 54.47 | 59.82 | 68.50 | 58.33–64.86 |
| cl | now | quiet | 425 | 8.65 | 11.25 | 15.55 | 23.52 | 14.18–16.42 |
| cl | v040 | spike | 175 | 43.25 | 60.65 | 67.63 | 81.00 | 63.60–76.78 |
| cl | v040 | quiet | 425 | 10.30 | 13.27 | 18.26 | 25.87 | 16.27–19.01 |

600 frames. In the first table each figure is the median of 7 runs, alternating, except
peak memory, which is the largest. `heap` is `now`'s `dz` with `DZ_REGIONS=0`. The second
table pools every run's frames of each kind.

## A server's memory over time (`bench_server.py`)

| Build | Time | Peak | After the big requests |
|---|---:|---:|---:|
| heap | 8.991 s | 30.7 MiB | 8.2 MiB |
| now | 6.762 s | 31.8 MiB | 7.8 MiB |
| v040 | 6.251 s | 29.8 MiB | 19.1 MiB |
| rust | 9.889 s | 20.4 MiB | 6.3 MiB |

Median of 3 runs, alternating, after one untimed run; the peak is the largest. "After" is
the average working set over the last 40% of the run, read every 5 ms.

## How `now` compares

The whole machine ran 2–5% slower this evening than this morning: the heap's `json` took
0.398 s against 0.378, and v040's `frame_systems` 6.511 s against 6.370. So `now` is set
against this evening's v040, and the morning's `stack` against the morning's v040.

| Program | `now` / v040, run | morning `stack` / v040 | `now` peak against v040 | `now` page faults against v040 |
|---|---:|---:|---|---|
| frame_systems | 0.86 | 0.87 | 23.5 against 19.3 MiB (morning 23.6) | 11.6 thousand against 821 thousand |
| frame_temps | 0.33 | 0.33 | 9.1 against 10.0 MiB | 3.3 thousand against 890 thousand |
| astar | 0.89 | 0.89 | 12.3 against 10.1 MiB (morning 12.5) | 8.3 thousand against 41 thousand |
| words | 1.05 | 1.00 | 32.7 against 32.7 MiB (morning 39.5) | 10.7 thousand against 14.9 thousand |
| expr | 0.98 | 0.95 | 88.4 against 110.5 MiB | 23 thousand against 50 thousand |
| json | **1.10** | 1.07 | 169.6 against 172.8 MiB | 44 thousand against 60 thousand |
| generics | 0.97 | 0.99 | 19.2 against 17.8 MiB | 6.1 thousand against 17.6 thousand |
| load_once | 0.94 | 0.93 | 134.1 against 134.0 MiB (morning 136.1) | 97 thousand against 129 thousand |
| parse_then_build | 1.06 | 1.03 | 211.4 against 325.5 MiB | 116 thousand against 132 thousand |
| raytrace | 1.00 | not run | 6.5 against 6.5 MiB | the same |
| nbody | 1.07 | not run | 5.5 against 5.4 MiB | the same |
| ecs | 1.01 | not run | 5.5 against 5.4 MiB | the same |
| short_threads | **1.16** | not run | 5.5 against 5.3 MiB | 92 thousand against 97 thousand |

- **`json` is still slower than 0.4:** 0.334 s against 0.304 s, 10% (the morning's `stack`
  was 7%). It is still faster than the heap (0.84), as v040 is (0.76).
- **`words`' peak is back to the heap's** (32.7 MiB, from 39.5 this morning), and `astar`'s,
  `frame_systems`' and `load_once`'s came down a little. `words` now runs 5% slower than
  v040, where the morning's `stack` ran level with it.
- **`short_threads`** (20,000 threads one after another) takes 1.16 times v040's time and
  1.15 times the heap's. On Linux, change 4 brought it to 1.07 times the heap's.
- **`nbody`** is 7% slower than v040 and 2% slower than the heap. It makes almost no
  allocations (1,568 page faults, 5.5 MiB), so this is not region memory.
- **`frame_systems`, frame by frame:** `now`'s median frame is 9.36 ms, 15% below v040's
  11.07 ms (morning: 19%). Its p99 is 57.3 ms, 9% below v040's 62.8 ms (morning: 14%). Both
  its spike-frame p99 (59.8 ms) and its quiet-frame p99 (15.6 ms) are below v040's range of
  per-run p99s (63.6–76.8 and 16.3–19.0 ms). Its page faults are 14 thousand against 1.57
  million (−99%), at 23.5 MiB of peak against 19.4 MiB (+21%, the same as the morning's).
- **The server after its big requests:** `now` holds 7.8 MiB, against v040's 19.1 MiB
  (−59%) and the morning's `stack` at 14.1 MiB. That is below the heap's 8.2 MiB and 1.24
  times Rust's 6.3 MiB. It runs 8% slower than v040 (6.76 s against 6.25 s; the morning's
  `stack` was 3% slower). Its peak is 31.8 MiB against v040's 29.8 (Rust's is 20.4).

## json, profiled

`json` is more than 3% slower than v040, so both builds of it were profiled, for about 7
minutes, as T-0480 asks. The traces were then decoded again with Windows' symbols: see "The
kernel's part" below. The profiler was Visual Studio's collector, `VSDiagnostics.exe`
with `CpuUsageHigh.json`, which samples the CPU without elevation. Its trace was decoded with
`xperf -a profile -detail` and `-a stack -butterfly`. `xperf`'s own kernel session needs an
elevated shell, which this was not.

Both builds of `json` came from `tests/bench_programs/json` copied outside the checkout,
built by each `dz` with `DZ_REGIONS=1 DZ_CFLAGS=/Z7 DZ_LDFLAGS=/DEBUG dz build --release --cc
cl`. That is `/O2`, as `bench_memory.py` builds it, plus symbols. Windows' own modules
(`ntoskrnl.exe`, `ntdll.dll`) are not symbolised: that needs Microsoft's public symbols,
which were not downloaded. Their time is known, but not which of their functions it is in.
The weights are microseconds of CPU, per run of `json`.

**Ten runs per session, two sessions per build, alternating.** `json` was run from a
`cmd.exe` loop, so its own functions did not resolve, but the split between user mode and
the kernel did:

| Build | Per run | In the kernel (`ntoskrnl.exe`) | In user mode |
|---|---:|---:|---:|
| now | 329.3 ms | 60.8 ms (18.5%) | 266.6 ms |
| v040 | 314.1 ms | 41.8 ms (13.3%) | 270.2 ms |

**One run per session, three per build, alternating**, launched directly, so `json.exe`'s
functions resolve. Exclusive time per run, the functions whose time differs most (profiled
runs are slower, 366.5 ms against 337.6):

| Function | now | v040 | now − v040 |
|---|---:|---:|---:|
| `ntoskrnl.exe` (the kernel, whole) | 65.2 ms | 51.9 ms | +13.3 ms |
| `ntdll.dll` (whole; v040's heap calls are here) | 7.8 ms | 15.9 ms | −8.1 ms |
| `json_Parser__object__o` | 18.6 ms | 10.7 ms | +7.9 ms |
| `std_ScopeArena__take_spare` | 7.2 ms | — | +7.2 ms |
| `dz_vt__std_Allocator__std_ScopeArena__realloc` | 4.9 ms | 11.3 ms | −6.4 ms |
| `json__write_fixed` | 26.0 ms | 21.8 ms | +4.1 ms |
| the CRT's `memmove` (`Mov1/3/5YmmBlocks`, `MoveSmall3/5`) | 7.0 ms | 2.8 ms | +4.3 ms |
| `json_Writer__write` | 21.7 ms | 24.0 ms | −2.3 ms |
| `std_ScopeArena__Allocator__resize_in_place` | 1.5 ms | — | +1.5 ms |
| `std_ScopeArena__Allocator__free_` | 4.0 ms | 2.9 ms | +1.1 ms |

Inclusive hits, one run of each (from the stack walks): parsing (`json_Parser__value__o`)
is 40.1% of `now`'s samples against 34.3% of v040's. Writing (`json_Writer__write`) is
17.7% against 20.9%. The region's `realloc` entry, with everything it calls, is 9.5%
against 13.8%. v040 also spends 6.5% in the CRT's `_realloc_base` and 4.0% in `_free_base`,
which `now` does not call at all.

The difference is in parsing, not writing, and it is not in `realloc`'s own path, which
costs less in `now`.

### The kernel's part, with Windows' symbols

The same traces, decoded again with Microsoft's public symbols
(`_NT_SYMBOL_PATH=<the PDBs>;srv*C:\symbols*https://msdl.microsoft.com/download/symbols`,
1.4 GB fetched, the user's go-ahead), name the kernel's functions. The kernel is
`ntoskrnl.exe` in the profile and `ntkrnlmp.exe` in the stack walks.

**Exclusive time per run**, the kernel functions whose time differs most:

| Function | now, direct | v040, direct | now, loop | v040, loop |
|---|---:|---:|---:|---:|
| `KiPageFault` | 17.8 ms | 4.4 ms | 18.6 ms | 4.2 ms |
| `MiDeleteVa` | — | 5.8 ms | 0.2 ms | 5.2 ms |
| `MiDeletePteRun` | 0.2 ms | 1.8 ms | 0.1 ms | 1.7 ms |
| `MiWsleFree` | 1.9 ms | — | 2.1 ms | — |
| `MiGetPageProtection` | 1.7 ms | — | 1.5 ms | — |
| `MiDeletePteList` | 1.1 ms | — | 1.3 ms | — |
| `MiUserFault` | 1.5 ms | 0.3 ms | 1.0 ms | 0.3 ms |
| `MiResolveDemandZeroFault` | 1.1 ms | 0.1 ms | 0.6 ms | 0.1 ms |

v040's kernel time is mostly memory being given back by its heap (`MiDeleteVa`,
`MiDeletePteRun`). `now`'s is page faults (`KiPageFault` and what it calls), and pages
leaving the working set (`MiWsleFree`, `MiDeletePteList`).

**Where it comes from** (the stack walks of two direct runs of each build, pooled; hits per
run, about 0.25 ms each; percentages of the run):

| Inclusive, with what it calls | now | v040 |
|---|---:|---:|
| the whole run (`json.exe!main`) | 1,442 | 1,262.5 |
| `KiPageFault`: page faults | 164.5 (11.4%) | 100.0 (7.9%) |
| `OfferVirtualMemoryInternal`: `DiscardVirtualMemory` | 36.5 (2.5%) | — |
| `VirtualFree` | 33.5 (2.3%) | — |
| `VirtualAlloc` | 6.0 (0.4%) | — |
| `std_ScopeArena__take_spare` | 37.5 (2.6%) | — |
| `RtlReAllocateHeap` (the heap's `realloc`, with its own copies and faults) | — | 87.0 (6.9%) |
| `RtlFreeHeap` (with `MiDeleteVa`) | 7.0 (0.5%) | 77.0 (6.1%) |

The page faults, by the `json.exe` code that takes them, hits per run:

| Faulting code | now | v040 |
|---|---:|---:|
| `json_Parser__object__o` | 66.0 | 26.5 |
| copies: the CRT's `memmove` routines in `now`; `ntdll!memcpy` (inside `RtlReAllocateHeap`) and the CRT's `memmove` in v040 | 46.5 | 45.5 |
| `json__generate__o`, `json_Parser__array__o`, `json__to_records__o` | 30.5 | 18.5 |

The calls to the system, from the stack walk of one run of `now`:

- **`DiscardVirtualMemory`** (as `OfferVirtualMemoryInternal`, which goes through
  `NtQueryVirtualMemory`, `NtUnlockVirtualMemory` and `NtSetInformationVirtualMemory`) is
  called from `std_ScopeArena__Allocator__free_`. That is reached when a `String` is dropped
  and when an array grows: `std_List_1_json_Member__grow_to` under `json_Parser__object__o`,
  `std_List_1_json_Json__grow_to` under `json_Parser__array__o`, and
  `std_List_1_std_String__grow_to` under `json__to_record__o`. In the runtime it is
  `dz_native_pages_discard` (`crates/dz_c/src/runtime.rs`), reached from `ScopeArena::discard`
  (`crates/dz_project/src/std/memory/scope_arena.dz`). That gives a freed block's whole
  pages back unless its region recurs, which `json`'s does not.
- **`VirtualFree`** (`MEM_DECOMMIT`, `MiDecommitRegion`) comes from `std_ScopeArena__drop` and
  `std_ScopePool__trim_slots` under it, when the region ends.
- **`VirtualAlloc`** comes from `std_ScopePool__commit_to` under `std_ScopeArena__grow`.

So, measured:

- **`now`'s extra time on `json` is its own way of giving memory back.** It discards each
  freed large block's pages (2.5% of the run) and decommits when the region ends (2.3%). It
  then takes more page-fault time (11.4% of the run against 7.9%), most of it in the parser
  writing into arrays as they grow (`json_Parser__object__o`: 66 hits against 26.5).
- **A discarded page stays committed** (`dz_native_pages_reuse` does nothing on Windows), so
  its next write faults in a zeroed page.
- **Per fault, `now`'s faults cost about twice v040's.** `now` takes fewer faults (43.7
  thousand against 60.2 thousand, from `bench_memory.py`), but more time in them: about 42 ms
  of `KiPageFault` a run, against 27. That is about 1.0 µs a fault against 0.44 µs, setting
  the profile's time against `bench_memory.py`'s counts, which come from other runs.
- **Copying faults about as much in both.** v040's copies are inside `HeapReAlloc`.
- **Against all this, `now` does not pay** v040's `HeapReAlloc` and `HeapFree` (13.0% of
  v040's run).

What to change, if anything, is the user's call.
