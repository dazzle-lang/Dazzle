---
id: T-0669
title: "A plain field of a local read as an `if`'s or a `switch`'s value sends the whole local to the heap"
milestone: M22
status: open
kind: bug
area: memory
---

Found going through the heap sites of `examples/roguelike` and the corpus (T-0138,
2026-12-15). A local that owns memory goes to the heap, "the value of a block", when one of
its plain fields is read as the value of an `if` or a `switch` arm, though reading an `i32`
takes nothing from it. `tests/run/breakout_sim` loses two whole `Game`s to it (`steady` and
`wild`, `src/main.dz:49` and `50`, for `if steady.score > wild.score { steady.score } else {
wild.score }` at line 62); they are in the corpus snapshot,
`placement__what_the_corpus_sends_out_of_a_region_is_pinned.snap`. A placement worse than
§14.6's own rules, so a bug (T-0398 is the work on heap sites as a whole).

```dazzle
struct Game {
    pub bricks: List<i32>
    pub score:  i32 = 0
}

fn play(seed: i32) -> Game {
    let mut g = Game{ bricks: List<i32>() }
    for i in 0..seed {
        g.bricks.push(i)
    }
    g.score = seed * 10
    return g
}

fn arm_only(a: i32, b: i32) -> i32 {
    let x = play(a)                     // heap: the value of a block
    let y = play(b)                     // heap: the value of a block
    let high = if a > b { x.score } else { y.score }
    return high + x.bricks.len() as i32
}
```

What it is and is not, by `dz placements` on variants of it:

| The `let high = …` | `x` and `y` |
|---|---|
| `if a > b { x.score } else { y.score }` | heap: the value of a block |
| `if x.score > y.score { x.score } else { y.score }` | heap: the value of a block |
| `if x.score > y.score { 1 } else { 2 }` | region |
| `x.score.max(y.score)` | region |
| `if a > 0 { x.bricks.len() } else { 0 }` | region |

So it is a place read straight as an arm's value: the walk from the local up to the block it
leaves seems to take `x.score` as `x` itself, moved out whole, without asking whether the
part read is plain data, which is a copy and leaves the local where it is.

**What done looks like.** A copyable part of a local read as a block's value is a copy (as
`is_copy` says of it), so the local stays in its region: the table's first two rows region,
a test in `crates/dz_flow/tests/placement.rs` beside T-0334's
`a_temporary_and_a_block_value_go_where_their_scope_puts_them`, and the region check
(`ties/body.rs`) agreeing (`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`).
A part that owns memory read the same way (`{ x.bricks }`) is a move and still leaves.
It changes where memory goes, so `python3 tools/bench_ab.py` before committing, and the
corpus snapshot's diff read line by line: `breakout_sim`'s two lines should go, and no other
should come.

## Where the code is

| Piece | Location |
|---|---|
| What becomes of a value, a block's tail value included ("the value of a block") | `escape_of` and its `is_tail_value` arm, `crates/dz_flow/src/placement.rs` (about line 3779) |
| A block's value followed out to the `if` or `switch` it is the value of (T-0334) | `valued_by` and `value_parents`, the same file |
| Whether a read is a copy | `is_copy`, the same file |
| What holds a part of a value | `holds_part`, the same file (a `Field` is not in it, so the leak is elsewhere in the walk) |
| The corpus's heap sites, pinned | `crates/dz_flow/tests/snapshots/placement__what_the_corpus_sends_out_of_a_region_is_pinned.snap` |
| The program that shows it | `tests/run/breakout_sim/src/main.dz`, lines 49, 50 and 62 |
