---
id: T-0318
title: A `return` inside a call's argument made the region check refuse the call's receiver
milestone: M22
status: done
done: 2026-11-29
kind: bug
area: ownership
---

Found by [T-0138](T-0138-game-ten-thousand-lines-test-ties.md)'s roguelike, 2026-11-29:
`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` failed on
`replay.dz`'s `action_from`, whose list of numbers is filled by
`n.push(word.parse_i64() or return error(…))`.

**Where the code is**

| Piece | Where |
|---|---|
| A region ending, and what still owns its sites, `region_end` | `dz_flow/src/ties/body.rs` |
| A jump out of a region's block, `unwind` | the same file |
| How much was held as each region's block began, `Regions::active_held` | the same file, set in `block_inner` |
| The test | `a_jump_out_of_a_call_abandons_what_the_call_held` in `dz_flow/tests/placement.rs` |

**What it was.** The proposer gave `n` the function's region; the check refused it as
"outlives `action_from`", and the list went to the heap. A `return` (or `break`) inside a
call's argument leaves the region's block while the call's receiver, `&mut n`, is held as
an operand already evaluated, and `region_end` counted every held value as outliving the
region. The jump abandons the call, so what it held dies with it. Harmless to the program,
which ran on the heap, but proposer and check must agree, and `n.push(x or return 0)` is
the ordinary way to fill a list from text.

**Fixed.** A region's block records how many values were held when it began. A jump out of
it counts only those; the rest belong to calls inside the block that the jump abandons.
What a binding from outside the block holds is still checked, through the bindings
themselves. Placement-only, no language change.
