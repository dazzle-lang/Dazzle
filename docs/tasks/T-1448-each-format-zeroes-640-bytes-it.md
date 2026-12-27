---
id: T-1448
title: Each format! zeroes 640 bytes it does not use
milestone: M22
status: open
kind: feature
area: std
filed: 2026-12-27
---

A `Formatter` holds 512 bytes for a stream's text and 64 for a number held back, and one is made for each `format!`, which uses neither where nothing has a width: 640 bytes are zeroed each time, 6% of the instructions of the bench
suite's `frame` (T-1447), and more of its time.

Every value is initialised (spec §6.2), so nothing in `std` can leave the two unset. Ways to look at: a formatter for a `String` that has no buffer, the two macros' families then making one each; the buffer in the
stream's own state; or a default the compiler knows is never read before it is written, for `std` alone.

## Where the code is

| What | Where |
|---|---|
| the two arrays | `crates/dz_project/src/std/core/formatter.dz`: `m_buf`, `m_held` |
| what a macro lowers to | `crates/dz_check/src/check/format.rs`: `formatter_call` |
