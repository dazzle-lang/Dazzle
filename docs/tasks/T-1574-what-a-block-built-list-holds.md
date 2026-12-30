---
id: T-1574
title: What a list built in a block holds went on the heap
milestone: M12
status: done
kind: bug
area: placement
filed: 2026-12-29
---

`let xs = { let mut l = List<String>(); l.push(name(1)); l }`: the list itself was in the region of `xs`'s block, and each text in it on the heap. The same went for a list built in an `if` or a `switch`, and for one handed
to a call from a block, `count({ …; l })`. A list, set or map written with its values (T-1563) is such a block, so its elements would all have been on the heap.

What is stored in a container that is moved out, whole, as the value of a block lives where that value does. Where the block's value is a temporary, that is the region of the block the temporary is made in.

## What stays on the heap

- What is stored in a list that is itself pushed into another: "stored in turn". The outer one may let go of it at any time.
- What is stored in a loop between the list and where its value goes: each pass would grow that region.
- What is taken out again (`pop`, `remove`), as from any other list.

## Measured

`tools/bench_ab.py` on Windows, clang, against the commit before T-1575, with T-1575, T-1576 and T-1577 in: the same C for all 16 programs, so none was timed. In the corpus two sites left the heap, and none went to it.

`tools/fuzz_place.py` writes lists built in a block since: 490 programs run and 250 under the address checker, clean with T-1577 fixed, a hole older than this that one of them found.

## Where the code is

| What | Where |
|---|---|
| A block's value that is a temporary | `Escape::Temporary` in `crates/dz_flow/src/placement.rs`, `value_left_in` and `block_value_target` in `placement/escapes.rs` |
| What is stored in the list | `stored_target` in `placement/stored.rs` |
| The test | `tests/run/block_built_list` |
