---
id: T-1469
title: A text's hash reads it a byte at a time
milestone: M12
status: open
kind: feature
area: std
filed: 2026-12-27
---

`dz_hash_str` is FNV-1a: a multiply for each byte, one after the other: a key of 8 bytes takes 14.5 ns, one of 40 50.4 and one of 64 78.0 (clang, i5-13500, the machine busy). A plain hash of eight bytes at a time takes 10.5, 17.7 and 23.3. Maps of short names are faster than Rust's as it is (0.48 to 0.58 of
its time), so this is for long keys, paths and sentences.

For the owner to decide, since a map's order is seen by a program: `for k, v in map` goes by slots, which go by the hash, so every program that prints a map as it comes prints another order after such a change.
The specification promises no order.

## Where the code is

| What | Where |
|---|---|
| the hash | `crates/dz_c/src/runtime/dz_rt.h`: `dz_hash_str` |
