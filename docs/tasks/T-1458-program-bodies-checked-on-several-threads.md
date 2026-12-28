---
id: T-1458
title: A program's bodies are checked on several threads
milestone: M12
status: done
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

## What was done

A body is checked against signatures alone, so the bodies are shared out over up to eight threads, one for each 2,000 expressions
of the program: a small one keeps to one. So are the defaults that each `impl` takes, the bodies that `staying_params` reads
(each as things were when the round began; one whose callees changed before its turn is read again there, so the answer is that of
reading them in turn), and the placement of each body in a build. What they say is put in the order of the bodies.

- `Ty` and `Hir` hold `Arc`s. On one thread that costs nothing that could be measured.
- Finding where each handle is made (`births::find`) reads every body, and lowers them on all the threads.
- What the second check works out of the whole program (`steps::ties::Program`) is behind a lock for each kind of answer, taken to look and to
  put, never while working one out: two threads may work out the same, and find the same.
- What is known of each type (`TypeTable::kept`) each thread keeps for itself.
- In a debug build of `dz` any program is shared out, so every test is a test of this.

| | Before | After |
|---|---|---|
| `dz check examples/roguelike`, all of it | 1,165 ms | 513 |
| its ownership | 885 | 250 |
| the placement of its `dz build` | 250 | 68 |
| its peak memory | 288 MiB | 305 |
| `dz check tests/run/collections`, all of it | 75 ms | 74 |

Windows, i5-13500, the least of 5 runs; the placement and the peak are of one and three. `dz check --format=json` of the 1,291 programs of the corpora says the
same, byte for byte, on eight threads as before on one.

## Where the code is

| What | Where |
|---|---|
| sharing out | `crates/dz_span/src/share.rs`: `on_each` |
| the checks | `check_each` in `crates/dz_flow/src/lib.rs` |
| the placement | `staying_params` and `place_inner` in `crates/dz_flow/src/placement.rs` |
| what the threads share | `crates/dz_flow/src/steps/ties/program.rs`: `Program`, `locked`, `asks_others` |
