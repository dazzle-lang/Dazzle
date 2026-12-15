---
id: T-0658
title: T-0509's placeholders on Windows 11: measure them on the i5-13500
milestone: M22
status: open
kind: feature
area: memory
---

T-0509 found that on Windows 10 (the i7-7700, 19045) a page committed into a range reserved
earlier, as the region stack's and the slots' were, costs about twice what a page of
`malloc`'s does at its first touch, and moved the Windows pages natives to placeholders: each
commit becomes a piece reserved and committed in one call, whose pages written in order come
in 64 KiB at a fault. That made `json`'s parse 0.4's again there. It was measured on Windows
10 only.

The i5-13500 (Windows 11 26100) never showed `json`'s gap, so its pages may fault at one cost
wherever they came from. If so, the fix costs it what the natives cost and buys nothing: a
commit is three calls where it was one, giving back a piece is a call of its own, about 5 ms
of `json`'s 180, and a piece being filled holds up to 15 pages it has not written. CI's
Windows runners (Server 2025, the same kernel) hold peak and faults, not time.

## How to work on it

1. On the i5-13500, the probe in the appendix of T-0509's record: `cl -O2 probe.c`, then
   each of its four cases in a process of its own, many times alternating. On the i7-7700
   case 2, the stack before T-0509, cost 1.6 µs a page, and the others 0.65 to 0.85.
2. `python tools/bench_ab.py --cc cl --base <dz of the commit before T-0509> --head
   target/release/dz.exe`, the whole suite.
3. If Windows 11 shows no difference in the probe and the suite is slower, choose placeholders
   by what the probe finds (by Windows build, say), and keep both measured.

## Where the code is

| What | Where |
|---|---|
| The Windows pages natives | `crates/dz_c/src/runtime.rs`, after `dz_native_sleep_nanos` |
| What was measured on Windows 10 | `tests/bench_programs/frame_systems/windows-json-2026-12-14.md` |
| Where memory comes from, per system | `docs/memory.md`, section 8 |
