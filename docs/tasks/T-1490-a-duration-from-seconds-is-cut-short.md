---
id: T-1490
title: A Duration made from seconds is a nanosecond short, and a millisecond with it
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-28
---

Found 2026-12-28 by the audit, calling what no test calls (T-0882).

`Duration::from_secs_f64(1.001).as_millis()` was 1000. 1.001 seconds are 1000999999.9999999 nanoseconds in an `f64`, and the
fraction was cut off, so every whole unit under it lost one too. It is so for one in fifty of the times written in milliseconds up
to 100 seconds, and for one in fifteen of a second's nanoseconds going to `as_secs_f64` and back.

**Done:** to the nearest nanosecond, as Rust's does, so what `as_secs_f64` gives makes the same `Duration` again, up to about 104
days, where an `f64` stops holding every nanosecond.

## Where the code is

| What | Where |
|---|---|
| the conversion | `from_secs_f64` in `crates/dz_project/src/std/time/duration.dz` |
| the test | `tests/run/std_seldom_called` |
