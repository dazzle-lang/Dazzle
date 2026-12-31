---
id: T-1608
title: Sorting integers by their digits, and a map that grows with fewer loads
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-31
---

The frame benchmarks were ported to Blood 0.0.28, a language with Dazzle's aims. Dazzle is
faster on `frame` and `frame_temps`, and was 1.65 times as slow on `frame_systems`: 2,970 ms
against 1,800. The most of that was `List::sort` on `u32` and `u64` keys, which Blood sorts by
their digits, and the next `HashMap`'s growth.

## What was done

**`sort()` on 48 or more integers of 32 or 64 bits, or `char`s, sorts by their digits.** Which of
two equal integers comes first cannot be told, so the order is the same. Nothing is allocated.

- Already in order, or all equal: one pass finds it.
- They differ in their lowest 8 bits at most: counted, and written again.
- 1,024 or fewer: two passes of up to 8 bits through a buffer on the stack, and what is still
  alike, mostly two or three, by insertion.
- More: split in place by up to 8 bits, and each part as above.

`sort_by`, floats, smaller integers and every other type compare, as before.

It takes some 40 KiB of stack at the worst, so **a system whose `usize` is under 64 bits sorts by
comparing, as before**: a microcontroller may not have it, and the web's stack is small.

`std` tells an integer by `compared_by_bytes(T)`, which only it may ask, and its sign by its name.
The name alone would not do: a program may declare a `struct u32`.

**`HashMap`**: `insert` and `get_or_insert` probe once, where they looked for the key and then for a
free slot, and growing reads the new arrays' addresses once. The order of the entries is the same.

## Measured

Linux, clang, one core, picoseconds for an element; the machine was in light use.

| | before | after | Blood |
|---|---:|---:|---:|
| `u32`, 100 | 7,378 | 3,779 | 3,154 |
| `u32`, 1,000 | 9,012 | 2,627 | 1,858 |
| `u32`, 85,000 | 12,781 | 4,453 | 4,660 |
| `u32`, 85,000 below 1,000 | 6,288 | 2,759 | 4,555 |
| `u64`, 1,000 | 9,091 | 2,778 | 1,868 |
| `u64`, 85,000 | 12,818 | 4,756 | 6,699 |
| map of 20,000: build | 24,449 | 23,459 | 8,988 |
| map of 20,000: read | 5,991 | 5,988 | 5,348 |
| map of 20,000: walk | 1,670 | 1,574 | 45 |

In order, reversed, organ pipe and nearly in order are 2 to 30 times as fast from 1,000 up. The one
thing slower is a list of about 60 that was already quick (all equal, three values, nearly in
order), by 0.2 to 0.5 ns an element: the buffer is cleared first.

`frame_systems` 2,970 to 2,290 ms. `tools/bench_ab.py`, 3 runs a side, before the counting pass was
added: `frame_systems` 0.777 of its time, no program marked worse, none with more memory.

Not measured: Windows, and MSVC, whose C compiler may not fold the comparisons of a type's name.

## What is left

The map. Blood's keeps its entries in one array in the order they were put in, beside a table of
their places, so growing moves four bytes an entry and a walk reads an array. Dazzle's moves every
entry and walks its slots. Closing that is another layout, with costs of its own (a removal leaves a
hole or moves an entry, and a read is two loads), so it is a decision and not a repair. Tried here and
left out: probing by a byte when growing, which mispredicts 45% more branches for no time gained.

## Where the code is

| What | Where |
|---|---|
| The sort by digits | `crates/dz_project/src/std/collections/radix_sort.dz` |
| Where it is chosen | `std/collections/sort.dz` (`sort`), `list.dz` (`sort_digits`) |
| The map's one probe, and growth | `std/collections/hash_map.dz` (`seek`, `place`, `grow_to`) |
| The query `std` asks | `TypeQuery::ComparedByBytes` in `dz_hir/src/lib.rs`; `dz_c/src/lower/operators.rs` |
| The tests | `tests/run/sorting` (`by_digits`), `tests/run/hash_map_churn` (`one_hash`) |
