---
id: T-0321
title: A view kept from a for over an iterator of the outer loop's variable survives a kill
milestone: M19
status: done
kind: bug
area: ownership
---

**Done 2026-11-30.** The guess was wrong: `c` was tied to `line[*]`, the place `row` points
at, where it should have been tied to `line`, the memory `row` is tied to. A `for` over a
view struct's `Iterate` built each element's tie from what the struct views (`o.target`), not
from that view's own tie (`o.tie`), so a kill of `line@text` reached `row` and not `c`. With
one loop the two are the same, which is why only nesting showed it. Fixed in the `For` arm;
`tests/flow/nested_for_view.dz` has both refusals, a kept word and a list of them, beside a
valid twin. The roguelike and every example check as before.

Found 2026-11-30 while prototyping [T-0313](T-0313-local-list-views.md), and on `master`
as it is (r174): not the prototype's. Safe code reads freed memory, which D-0094 says it
never does.

```dz
fn main() {
    let mut line = String("a b,c d")
    let mut keep = ""
    for row in line.split(",") {
        for c in row.split(" ") {
            keep = c
            break
        }
    }
    line.push_str("x")          // may move `line`'s text
    println!("{}", keep)        // accepted: should be DZ0413
}
```

Each of these is refused, as it should be: the same with no inner loop (`keep = row`,
`keep = row.trim()`), the inner loop over a range (`for i in 0..2 { keep = row }`), the
outer loop over a range, `row` a `let` rather than a loop's binding, and the inner loop
written by hand (`let mut it = row.split(" ")`, `keep = it.get()`). So it takes a `for`
whose iterator is made from the outer `for`'s binding.

## Where the code is

| Piece | Where |
|---|---|
| A `for`'s bindings and what they view (`fresh`), and when its subject counts as a temporary (`over_temporary`, `temporary`) | `crates/dz_flow/src/ties/body.rs`, the `For` arm, ~4600–4700 |
| The loop's fixpoint, with the iterator kept under a made-up local (`iterator_key`) | `walk_loop`'s body, `crates/dz_flow/src/ties/body.rs` ~2745–2850 |

**A guess, not checked:** `row.split(" ")` is taken for an iterator over a temporary, so
`c` is bound as a view of `c` itself rather than of `line`, and nothing kills `c` when the
loop ends.

**What it would take.** Find which branch binds `c`, fix it, and add the program above to
`tests/flow/` with its `// expect: DZ0413`, beside a valid twin.
