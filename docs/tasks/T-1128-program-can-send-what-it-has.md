---
id: T-1128
title: A program can send what it has printed at once
milestone: M22
status: done
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-34](../audit-game-2026-12-24.md#game-34), answered by the owner on 2026-12-24.

Decided in D-0233: **`std` has a function that sends out what `print!` and `println!` hold**, which `dz api` finds. `println!` itself stays as it is: into a pipe it is held until the buffer fills or the program ends, since a write at each line would cost every program that prints much. Whether to write by line is not to be measured now.

## Where the code is

| What | Where |
|---|---|
| `io::flush`, which it is now (D-0283) | `crates/dz_project/src/std/modules/io/flush.dz` |
| Its C | `dz_native_process_flush` in `crates/dz_c/src/runtime/files.c`, declared in `runtime.rs` |

**Done** (2026-12-24): `Process::flush()`, beside `Process::exit`, which already did it on the way out. `dz api search
flush` finds it. It gives nothing back, as `println!` does: a standard output that is closed is no error of the
program's. It is `File::flush`'s name for the same thing; a `File` for standard output would have been a larger
promise, a handle that must not be closed. `println!` is unchanged, and `eprintln!` was never held.

Test: `io_flush_sends_out_what_was_printed` in `crates/dz/tests/run/command.rs`, which reads a line through a
pipe while the program waits to be told to end.
