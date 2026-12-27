---
id: T-1436
title: The new reference checker follows what runs at the same time
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

Stage 4 of T-1394, its second part: the calls of a `parallel` block, the passes of a `parallel for`, `lends`, and what a `#[thread_local]` static has (spec §22.3, §22.4, §22.7, §22.12, §7.7). `DZ0424`, `DZ0425`,
`DZ0426`, `DZ0430`, `DZ0433`, `DZ0434` and `DZ0441` are this check's too, and `tools/steps_compare.py` no longer sets them apart: its `later` column is gone.

## The rules

- **Of each call of a block, everything it reaches is taken, with whether it may write there**: what its arguments lead to, and what it runs reaches through handles of its own. Two that meet, one of them
  writing, are told.
- **A pass writes the element that it is given and nothing else from outside the loop.** The loop's number for a pass is no other pass's, and stands for one element of what a run is of too: two elements
  of `rows[1..]` are two of `rows`.
- **A closure writes what its body writes.** Its type does not say. A `&mut` is captured by a `&` to it, and written through that, so the type of the capture does not say either: the body is asked.
- **An index does to what it looks in what the body of its `index` or `index_mut` does**, and no more: `x += ys[0]` finds an element, though `index_mut` is the one chosen.
- **What another thread is only given to read is in no signature**, so whether a parameter goes to one is asked of the bodies, one after another, only in a program with a `#[thread_local]` static.

## Where the code is

| What | Where |
|---|---|
| calls together, passes, `lends` | `crates/dz_flow/src/steps/ties/together.rs` |
| what a body does with what it is given | `crates/dz_flow/src/steps/ties/given.rs` |
| what a closure captured, in two slots | `slots.rs`, `WRITTEN` and `ONLY_READ`; `Walk::writes_captured` |
| the number of a pass | `steps/loops.rs`; `Places::is_of_a_pass` |

## What it says that today's check does not

Neither is a good program refused. In `tests/errors`: `DZ0425` at `closure_given_to_a_thread.dz:56` and `:118` and at `parallel_for_lends_outside.dz:10`, functions that have another mistake; and `DZ0433` a second time at
`parallel_for_reads_its_container_by_another_name.dz:41`. Where a mistake is on several lines the two may name different ones.

## While both checks decide

A function that runs, in a block, a closure which writes through a `&mut` parameter it captured has to say `lends n` (§22.12). The first check does not see that write and says `DZ0426`, more than the body lends, so `decide`
in `crates/dz_flow/src/lib.rs` drops that code where the second check does not say it too. It guards nothing at run time: it says only that a clause promises more than the body does.

`lends` alone moves nothing at the caller. What is placed in a shared region is what the callee may grow, which its `kills` says, and a closure kills nothing that it captured (`DZ0438`):
`what_only_closures_write_on_another_thread_stays_in_the_region` in `crates/dz_flow/tests/placement/threads.rs`.

## What a program of 0.5 may notice

- **Two closures that write two fields of one `&mut` parameter are `DZ0424` when a block runs both.** §22.7 gives a call all that its closure captured, and a local and `self` were refused already. The way out, which the message
  names, is to call what writes each field: `parallel { add(&mut p.a)  add(&mut p.b) }`. The owner's call, 2026-12-27; to follow the fields instead is T-1443.
- **A function whose closure writes through a `&mut` parameter, run by a block or in every pass, needs `lends`** (`DZ0425`). `dz fix` writes it.
- **Two calls of a block that write one place through a captured `&mut` are `DZ0424`** (T-1437), and **a pass that indexes what is outside the loop with an `index_mut` which writes more than it finds is `DZ0430`** (T-1438).
  Both were races.
- **A pointer made from a reference with no cast is followed as the reference is**: `let p: ^mut i32 = &mut xs[0]`, then `xs.push(1)`, then `p^` is `DZ0413`, which it was not. The list may have moved, and
  §6.7 leaves unchecked only what a cast or arithmetic makes and what a struct holds.
