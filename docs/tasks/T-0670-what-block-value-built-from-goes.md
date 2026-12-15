---
id: T-0670
title: "What a block's value is built from goes to the heap: an arm's locals, and the arguments of the call that is its value"
milestone: M22
status: open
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

## Where the code is

| Piece | Location |
|---|---|
| "the value of a block": a tail value leaving its block | `escape_of`'s `is_tail_value` arm, `crates/dz_flow/src/placement.rs` (about line 3779) |
| T-0334's rule, the block's own value followed out to its `switch` or `if` | `valued_by`, `value_parents` and `copied_by_value`, the same file |
| What a call's result holds of its arguments | `holds_part` and `boxes_argument`, the same file; a result's `in a@home` is read where `Up::Expr` follows a value into its holder |
| The game's case | `tree_for`, `examples/roguelike/game/src/tactics.dz` |
| The benchmark's case | `prepare`, `tests/bench_programs/json/src/main.dz`, lines 598 to 611 |
| The corpus's heap sites, pinned | `crates/dz_flow/tests/snapshots/placement__what_the_corpus_sends_out_of_a_region_is_pinned.snap` |
