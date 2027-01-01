---
id: T-1628
title: A value in a block that a return in a loop gives back goes on the heap
milestone: none
status: open
kind: bug
area: memory
filed: 2027-01-01
---

Found 2027-01-01 in `std`'s reader of a `.env` file, whose line was written another way; a program of anyone's may have the same one.

```dz
fn find(words: &[]&str, upper: bool) -> String? {
    for &w in words {
        if w == "b" {
            return if upper { String("B") } else { String::from(w) }
        }
    }
    return none
}
```

Both texts are `heap: made on every pass of a loop` in `dz placements`. Written `return String::from(w)` the text is made where the caller keeps the result, as it is with the `if` and no loop around it. A
`return { … }`, a `return unsafe { … }` and a `switch` are the same. The program is right and slower than it need be.

What is made on every pass and does not leave with it may not go in the caller's region, which would grow. A value that `return` gives back is made on one pass only, and both the placement (`result_target`) and the region
check (`Refusal::EveryPass`) know that of a call written right after `return`, by `returned_at_once`. In the `.env` reader the two did not agree: placement proposed the region and the check put it back on
the heap, which `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` reported.

## Where the code is

| What | Where |
|---|---|
| The placement's rule | `result_target` in `crates/dz_flow/src/placement/escapes.rs` |
| What both ask | `returned_at_once` in `crates/dz_flow/src/placement.rs` |
| The region check's | `Refusal::EveryPass` in `crates/dz_flow/src/ties/body/regions.rs` |
| The test that compares the two | `crates/dz_flow/tests/placement.rs` |
