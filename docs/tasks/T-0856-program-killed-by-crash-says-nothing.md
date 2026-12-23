---
id: T-0856
title: A program killed by a crash says nothing
milestone: M4
status: done
kind: bug
area: tooling
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-79](../audit-2026-12-22.md#aud-79): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/main.rs`, about line 1331
- `crates/dz/tests/run.rs`

Done 2026-12-23. `dz run` says `the program crashed: segmentation fault (signal 11)`, or on Windows
`access violation (0xC0000005)`, with what to do about it, and exits with 128 and the signal as a shell does
(a panic is 134 on Linux and macOS; Windows keeps 1). `dz test` says it under the test, and `--format=json` as
`crashed`. A program Windows could not start for want of a DLL says that. The runtime's fault handler writes
out what the program had printed. `a_crash_is_said` in `crates/dz/tests/run.rs`.
