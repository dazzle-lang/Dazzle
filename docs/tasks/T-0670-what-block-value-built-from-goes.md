---
id: T-0670
title: "What a block's value is built from goes to the heap: an arm's locals, and the arguments of the call that is its value"
milestone: M22
status: done
kind: bug
area: memory
---

Found going through the heap sites of `examples/roguelike` (T-0138, 2026-12-15). T-0334 put
a block's own value where the expression it is the value of lives: `return switch k { case 0
{ leaf("a") } … }` builds `leaf("a")` where the caller keeps the result. What that value is
built from was left out. **The arguments of a call that is an arm's value**, when its result
lives in their home (`pair(a, b) -> Box<Node> in (a@home, b@home)`), and **a local of the arm
moved into its value**, go to the heap, "the value of a block". The same code outside a block
places them with the result. A placement worse than §14.6's own rules, so a bug (T-0398 is
the work on heap sites as a whole).

```dazzle
union Node {
    Leaf { name: String }
    Pair { a: Box<Node>, b: Box<Node> }
}

fn leaf(name: &str) -> Box<Node> {
    return Box(Node::Leaf{ name: String(name) })
}

fn pair(a: Box<Node>, b: Box<Node>) -> Box<Node> in (a@home, b@home) {
    return Box(Node::Pair{ a: a, b: b })
}

fn direct(k: i32) -> Box<Node> {
    return switch k {
        case 0 { leaf("zero") }             // result: where the caller keeps it
        default {
            let x = leaf("x")               // heap: the value of a block
            pair(x, leaf("y"))              // pair: result; leaf("y"): heap
        }
    }
}

fn plain() -> Box<Node> {
    return pair(leaf("x"), leaf("y"))       // all three: result
}
```

`if` is the same (`return if k == 0 { leaf("zero") } else { pair(leaf("x"), leaf("y")) }`:
both `leaf`s in the `else` on the heap), and so is `let n = switch …` then `return n`.

**Where it shows.** `examples/roguelike`'s behaviour trees, `tree_for` in
`game/src/tactics.dz`: 23 of the game's 92 heap sites, every `when`, `sometimes` and
`deed` built in an arm and handed to `first` or `when`. They cost nothing there, since the
trees are planted once into a `static` `Once`, which is on the heap anyway. In the
`json` benchmark, `Plan::Object{ fields: fields }` at `src/main.dz:610`, its `fields` and
each `Key`'s text built in the `else` (lines 601 and 608), once for each type planned. Any
builder of trees by cases, a parser's or a compiler's, meets it.

**What done looks like.** An arm's local moved into the arm's value, and an argument held by
the call that is the value (`holds_part`, or a result `in` the argument's home), go where the
block's value goes, as they do outside a block: `direct`'s three sites "result", a test
beside T-0334's `a_temporary_and_a_block_value_go_where_their_scope_puts_them` in
`crates/dz_flow/tests/placement.rs`, and the region check (`ties/body.rs`) agreeing. It
changes where memory goes: `python3 tools/bench_ab.py` before committing (`json` is the
bench program it reaches), and the corpus snapshot's diff read line by line: `json`'s two
lines should go and none come.

## Done (2026-12-15)

**The fix.** The escape walk, which places locals and arguments, stopped at a block's last
statement with "the value of a block". It now follows the value out as T-0334 follows a
site: to the `switch`, `if` or block it is the value of (`valued_by`), and on to where that
goes, a `let`, a `return`, a call's argument. Two things differ from a site's path:

- What is reached through an arm is made on that arm's path only, so a container that
  stores it is never taken to store it as surely as an argument (`direct: false`).
- A value that only stays where it ends up stays in the `let` that keeps the block's value
  (`Escape::Held`), not in the arm it was made in, which it outlives; anywhere else it keeps
  the heap.

The region check refuses none of it (`ties/body.rs` already followed a block's value out,
through `value_parents`).

**What moved.** `examples/roguelike`: 89 heap sites to 66, the 23 of `tree_for`'s behaviour
trees and `powers.dz:431`'s `r.word`, now with the tree they build (the trees go into a
`static` `Once`, so this is the heap anyway). In the corpus snapshot, `json`'s two lines did
not go, as this task expected: their reason changed, from "the value of a block" to "stored in
`self.m_plans[…]`". Outside a block the same code goes there too (`m_plans[slot] = plan`
assigns into a field of the planner the method was lent), so the heap was right and only its
reason was wrong. T-0669's `owning_part`, `let kept = if a > 0 { x.bricks } else { … }`, now
places `x` in the function's region with `kept`, not on the heap.

**Measured** (`tools/bench_ab.py --instructions`, Linux, clang, seven runs a side; the
roguelike is not a bench program):

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | Minstr before | Minstr after |  | changed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| astar | 301.5 | 301.9 | 1.001x | 9.6 | 9.6 | 4391 | 4392 | 3320.9 | 3320.9 | 1.0000x |  |
| double_buffer | 724.4 | 724.5 | 1.000x | 10.6 | 10.5 | 3902 | 3903 | 11057.8 | 11057.8 | 1.0000x |  |
| double_buffer run | 720.5 | 719.8 | 0.999x | 7.5 | 7.5 | 2374 | 2372 | 11056.4 | 11056.4 | 1.0000x |  |
| ecs | 122.6 | 123.7 | 1.009x | 1.9 | 1.9 | 136 | 136 | 3091.5 | 3091.5 | 1.0000x |  |
| ecs_frames | 223.2 | 225.8 | 1.012x | 11.1 | 11.0 | 2538 | 2537 | 4368.8 | 4368.8 | 1.0000x |  |
| ecs_frames fresh alone | 230.9 | 230.3 | 0.997x | 10.3 | 10.2 | 2290 | 2291 | 4317.8 | 4317.8 | 1.0000x |  |
| ecs_frames kept lent | 218.9 | 218.6 | 0.999x | 9.6 | 9.6 | 2163 | 2165 | 4237.1 | 4237.1 | 1.0000x |  |
| ecs_frames kept alone | 225.1 | 224.2 | 0.996x | 9.0 | 9.1 | 1996 | 1997 | 4234.9 | 4234.9 | 1.0000x |  |
| ecs_frames fresh buffered | 222.4 | 221.1 | 0.994x | 10.6 | 10.6 | 2364 | 2363 | 4187.5 | 4187.5 | 1.0000x |  |
| ecs_frames kept buffered | 221.0 | 222.2 | 1.005x | 10.5 | 10.4 | 2347 | 2347 | 4178.2 | 4178.2 | 1.0000x |  |
| expr | 92.4 | 92.5 | 1.001x | 86.5 | 86.5 | 3256 | 3258 | 1033.7 | 1033.7 | 1.0000x |  |
| frame | 185.5 | 184.7 | 0.995x | 2.8 | 2.7 | 397 | 395 | 2815.3 | 2815.3 | 1.0000x |  |
| frame_systems | 3132.8 | 3126.3 | 0.998x | 21.1 | 21.1 | 6781 | 6781 | 39621.8 | 39621.8 | 1.0000x |  |
| frame_temps | 223.6 | 223.3 | 0.999x | 5.6 | 5.6 | 1920 | 1920 | 5116.2 | 5116.2 | 1.0000x |  |
| generics | 476.2 | 477.2 | 1.002x | 15.7 | 15.6 | 2161 | 2160 | 3842.2 | 3842.2 | 1.0000x |  |
| json | 125.1 | 125.1 | 0.999x | 151.1 | 151.1 | 5595 | 5596 | 1700.9 | 1700.9 | 1.0000x |  |
| load_once | 70.9 | 70.9 | 1.000x | 125.7 | 125.6 | 4614 | 4613 | 808.4 | 808.4 | 1.0000x |  |
| nbody | 259.6 | 262.6 | 1.012x | 2.2 | 2.2 | 248 | 258 | 27852.4 | 27852.5 | 1.0000x |  |
| parse_then_build | 169.4 | 168.7 | 0.996x | 171.3 | 171.9 | 36177 | 35958 | 2871.7 | 2871.7 | 1.0000x |  |
| raytrace | 466.5 | 467.0 | 1.001x | 3.2 | 3.3 | 480 | 481 | 5505.6 | 5505.6 | 1.0000x |  |
| short_threads | 380.5 | 376.5 | 0.990x | 1.9 | 1.9 | 109 | 109 | 329.9 | 330.0 | 1.0002x |  |
| words | 115.0 | 114.9 | 0.999x | 27.7 | 27.8 | 2267 | 2268 | 1623.2 | 1623.2 | 1.0000x |  |

Not measured on Windows.

**Tests.** `what_a_block_value_is_built_from_goes_where_the_value_goes` in
`crates/dz_flow/tests/placement.rs`: the task's `direct`, the `if` and `let n = switch …`
forms, and `plain`, all "result"; a block value kept in a `let` in the function's region; one
pushed on every pass of a loop on the heap; the region check refusing none.
`a_plain_part_read_as_a_block_value_leaves_its_local_in_place` updated for `owning_part`.

## Where the code is

| Piece | Location |
|---|---|
| "the value of a block": a tail value leaving its block, now followed out | `fate_as`'s `is_tail_value` arm, `crates/dz_flow/src/placement.rs` |
| T-0334's rule, the block's own value followed out to its `switch` or `if` | `valued_by`, `value_parents` and `copied_by_value`, the same file |
| What a call's result holds of its arguments | `holds_part` and `boxes_argument`, the same file; a result's `in a@home` is read where `Up::Expr` follows a value into its holder |
| The game's case | `tree_for`, `examples/roguelike/game/src/tactics.dz` |
| The benchmark's case | `prepare`, `tests/bench_programs/json/src/main.dz`, lines 598 to 611 |
| The corpus's heap sites, pinned | `crates/dz_flow/tests/snapshots/placement__what_the_corpus_sends_out_of_a_region_is_pinned.snap` |
