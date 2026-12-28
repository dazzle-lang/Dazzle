---
id: T-1501
title: Generics are instantiated while the bodies are checked
milestone: M12
status: done
kind: feature
area: driver
filed: 2026-12-28
---

What instantiation has to say of a program (`DZ0536`, and what each instance may do of `#[main_thread]`) reads the checked tree and the
types, and nothing the ownership check finds, so the two run at the same time, on threads of their own (T-1458). The editor keeps both from one
analysis to the next, by thread, and runs one after the other.

| `dz check`, least of 7 runs, a quiet machine | after T-1458 | now |
|---|---|---|
| `examples/roguelike`  | 513 to 526 ms | 460 ms |
| `tests/run/collections` | 75 ms | 68 ms |
| peak memory, roguelike | 306 to 323 MiB | 379 to 381 MiB |

The memory is both halves being in it at the same time. A build needs what instantiation makes for its C afterwards, so there it is the check
that is over sooner.

`dz check --timings` says under `instantiate generics` what was left of it once the bodies were checked.

## Where the code is

| What | Where |
|---|---|
| both | `analyse_selecting` in `crates/dz_driver/src/lib.rs`: `making` |
