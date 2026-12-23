---
id: T-0867
title: Small library faults
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-57](../audit-2026-12-22.md#aud-57): **low**, ran, or read where marked. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `shared_arena.dz`, about line 60

## Done (2026-12-23)

- **A `Path` with a zero byte** names nothing: `dz_wpath` and `dz_path` (`crates/dz_c/src/runtime.rs`) give the
  system a name no file has, so `safe.txt\0.png` no longer opens `safe.txt`.
- **`lines()`** drops a `\r` only with the `\n` after it (`Lines::get`).
- **`Directory::create`** over a file gives `AlreadyExists`: the code is read before `is_dir` clears it.
- **`Duration::from_secs`, `from_millis` and `from_micros`** stop at the longest (`nanos_in`).
- **`fract`, `rem_euclid` and `wrap`** never give the end of their range (`crates/dz_c/src/num.rs`).
- **A `.ReadWrite` file** moves to where it is between a read and a write (`File::turn`).
- **`Directory::list`** keeps a `\` in a name (`Path::entry`), and only a letter, a `:` and then `/` or nothing is a
  drive. That a name on Linux may hold a `\` is not tested: this was written on Windows, where none can.
- **`SharedArena`** waits on a `Mutex`'s lock, where it spun without a pause.

**The unseeded hash is not changed**: seeding it would put a map in another order every run, which is a choice for
the user: [D-0194](../decisions/D-0194-whether-text-hash-seeded.md).

Tests: cases in `tests/run/files`, `text`, `time` and `math`, the same with clang, gcc, `cl.exe` and TCC.

Measured with `tools/bench_ab.py` on Windows, clang, since the lock is on the way of every allocation another
thread may make: `frame_systems` 6826.0 to 6866.0 ms (1.006x, nine runs; five had said 1.034x), `short_threads`
0.979x, `double_buffer` 0.976x and its run alone 0.953x; memory and page faults the same. Not measured on Linux or macOS.
