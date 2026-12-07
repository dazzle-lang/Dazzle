---
id: T-0397
title: A value made on every pass and returned through a local is offered the caller's region
milestone: M22
status: done
kind: feature
area: ownership
---

**Needs no input.** Not unsafe: the region check refuses the placement and the value goes
to the heap. Found 2026-12-05 by the language probe, through
`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`, which holds the
proposer and the check to agree on every program in the corpus.

```dz
fn loop_carried(n: i32) -> String {
    let mut acc = String::from("start")
    for i in 0..n {
        let piece = make(i)      // proposed: the caller's region; the check: made on every pass
        if i % 2 == 0 {
            acc = piece
        }
    }
    return acc
}
```

The same for `best = candidate` with `candidate = w.clone()`, returned after the loop. The
proposer follows `piece` to `acc` and `acc` to the result, and proposes where the caller
keeps it (`kept_in`, `Escape::Returned`) without asking whether the loop runs more than
once; the check (`ties/body.rs`, `Refusal::EveryPass`) refuses a site made on every pass of
a loop its region outlives unless it is kept each pass, grows a local from itself, or is
returned at once. Used in the function instead of returned, the proposer's `held_target`
asks, and places it on the heap itself.

`a_returned_value_is_built_where_the_caller_keeps_it` (`found`) and
`a_value_that_holds_the_one_it_replaces_keeps_its_region` (`first_big`) pin the check's
demotion as it stands, and `grown` the case that must keep the caller's region: a tree
that grows from itself.

**What it would take.** In `kept_in`'s `Escape::Returned`, when the site's block is in a
loop, propose the caller's region only where the check would accept it, from the same
rules: move `returned_at_once` and `let_returned_at_once` from `ties/body.rs` into
`placement.rs` as free functions both call, and follow the value to the local it is held by
so `grown_by` is asked of that local (a first try that asked it of the site refused
`grown`). Then the two tests' demotions become the proposer's own heap decisions.

**Done 2026-12-07.** `kept_in`'s `Escape::Returned` asks `result_target`, which proposes the
caller's region for a value made in a loop only when the pass that makes it returns it
(`returned_at_once`, now a free function in `placement.rs` that the check calls too) or when
`grown_by`, asked of the value's own statement and so of the local that holds it, names a
local declared outside every loop; otherwise the heap, "made on every pass of a loop", the
check's own words. `loop_carried` is placed on the heap by the proposer; `found` and
`first_big` keep their decisions with nothing demoted, and `grown` keeps the caller's region.

## Where the code is

| What | Where |
|---|---|
| The proposer's case | `result_target`, from `kept_in`'s `Escape::Returned`, in `crates/dz_flow/src/placement.rs`; `held_target` beside it |
| The rule both read | `returned_at_once`, `let_returned_at_once` in `crates/dz_flow/src/placement.rs`; `crate::storing::grown_by` |
| The check's rule | `Refusal::EveryPass`, `grown_each_pass` in `crates/dz_flow/src/ties/body.rs` (`region_site`) |
| The tests that pin it | `crates/dz_flow/tests/placement.rs`: `a_returned_value_is_built_where_the_caller_keeps_it` (`found`, `loop_carried`), `a_value_that_holds_the_one_it_replaces_keeps_its_region` (`first_big`, `grown`) |

**Done when** `loop_carried` above, returned, is placed on the heap by the proposer, and
`grown` keeps the caller's region.
