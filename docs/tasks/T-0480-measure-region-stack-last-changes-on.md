---
id: T-0480
title: Measure the region stack's last changes on Windows
milestone: M22
status: open
kind: feature
area: memory
---

The region stack was measured on Windows (i7-7700, `cl`) on 2026-12-08 morning
(`tests/bench_programs/frame_systems/windows-stack-2026-12-08.md`). Seven changes since were
measured on Linux only (T-0476):

1. a reservation's first 4 MiB in small pages (no effect on Windows expected);
2. a one-off region's big holes give their pages back, with `DiscardVirtualMemory`;
3. a trim keeps 64 KiB above the top, not a MiB;
4. a thread's reservations kept for the next thread (`dz_native_pages_release`, an
   `SRWLOCK`), and the pool giving back only what it committed;
5. `free` and `realloc` reading the thread-local pool only off the region's chunk;
6. the heap-chunk fallback when a reservation fails;
7. a stack of 16 GiB, from 64, and 8 slots a thread, from 64; a full stack falls back to
   heap chunks (T-0478; reserving cost the same at every size on Linux, so check that on
   Windows with `short_threads`).

None has been compiled with `cl` yet (CI's msvc row compiles it once on `master`). What to
run on the user's Windows machine, about 15 minutes in all (the user's limit):

- `python tools/bench_memory.py --cc cl --build v040=<0.4's dz.exe> --build stack=target/release/dz.exe`,
  which now includes `short_threads` (20,000 threads one after another; on Linux the stack
  went from 2.37 to 1.07 times the heap's time with change 4).
- `python tools/bench_server.py --cc cl` with the same builds, for the held memory after a
  burst (change 3: 12.3 to 6.1 MiB on Linux).
- `python tools/bench_frame_systems.py` with the same builds, frame p50 / p99.

Open from the morning's run and to settle with this one: `json` was 7% slower than 0.4 on
Windows (0.314 s against 0.294), not reproduced on Linux; change 5 removes three dependent
loads from each of its 1.4 million frees and grows, which may be the difference. If it is
still slower, profile it with the Visual Studio profiler or `xperf` before guessing.

What instructions say (Linux, callgrind, 2026-12-08, the stack at T-0478 against 0.4): `json`
runs 1.718 billion against 1.706, 0.7% more. `realloc` no longer inlines `resize_in_place`,
which costs 14.9 million as a call of its own while `realloc` itself costs 4.0 million less;
`free` costs 2.8 million more (the region's chunk tested first, then the slots); malloc's
own work, 2.1 million, is gone. So 7% on Windows is not instructions on the path both share:
look at what Windows does differently, its `_Thread_local` loads (whether `free` and
`realloc` still reach `in_slots` for `json`'s blocks), its page faults (the run's
`PageFaultCount` against 0.4's), and the cost of a commit, before the code.

What is known of Windows' costs, from reading (2026-12-08, sources named): a
`cl` executable reads a `_Thread_local` with three dependent loads (`gs:[0x58]`, the
module's slot, the variable) and a fourth for `_tls_index`, where Linux takes one; `cl
/GA`, for executables only, drops the index load, so a build of an executable might pass it
(measure it with `json`). A first touch of a committed page costs about 0.7–1 µs (Bruce
Dawson, randomascii, 2014, on Windows 7; none published for 10 or 11), with the zeroing of
freed pages paid again in the System process, so the faults the stack saves are worth more
than they look in a process's own time. Nothing makes committed private memory resident in
one call but `VirtualLock`, capped by the working-set minimum; large pages need a
privilege and cannot be committed into a reservation, so neither fits the stack.

Record the numbers in a new `windows-stack-<date>.md` beside the first and in D-0156's
Windows table.

## Where the code is

| What | Where |
|---|---|
| How to build and run on Windows | "How to measure it on Windows" in `docs/tasks/T-0476-should-regions-keep-arrays-growing-hashmap.md` |
| The tools | `tools/bench_memory.py`, `tools/bench_server.py`, `tools/bench_frame_systems.py` |
| The morning's numbers | `tests/bench_programs/frame_systems/windows-stack-2026-12-08.md` |
