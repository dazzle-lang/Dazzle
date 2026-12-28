---
id: T-1458
title: A program's bodies are checked on several threads
milestone: M12
status: open
kind: feature
area: ownership
filed: 2026-12-28
---

`dz check examples/roguelike`, 10,200 lines, takes 1.4 s, and 1.0 s of it is the ownership check, on one core
(Windows, i5-13500). Where that second goes, from 36 stacks of a debug build taken through it:

| Part | Share |
|---|---|
| `placement::staying_params`, which only a program with a `#[no_heap]` needs in `dz check`: `inputs_left` runs the first check's analysis over each body again | a third |
| The second check, `steps::ties`: half of it `births::find`, which lowers every body where the program has an `Rc` | two fifths |
| The first check, `ties::analyse_body_writing`, and the moves | the rest |

A body is checked against signatures alone, so the bodies can be shared out: `check_files_with` in
`crates/dz_flow/src/lib.rs` is the loop, and `inputs_left` may go the same way within a round of
`staying_params`. In the way of it:

- `Ty` holds `Rc`s (`crates/dz_hir/src/ty.rs`), and so do `Hir` and what a layer keeps; an `Arc` costs
  something everywhere, to be measured first;
- `steps::ties::Program` and `RcWrites` keep what they work out in cells, so each thread has its own or
  they are worked out before.
