---
id: T-0652
title: The checker overflows its stack on a struct that holds an Rc of itself, passed as &mut in a recursive call
milestone: M22
status: open
kind: bug
area: ownership
---

`dz check` dies with `thread 'dz' has overflowed its stack`, with no diagnostic (debug and
release, 2026-12-14, at 7bad4776). Met by the user on a tree of `Rc<Node>`s with a `Weak`
parent. `births.rs` is in `v0.4.1` and not `v0.4.0`, so this is in the released compiler.

The smallest program found that does it:

```dz
struct Node {
    pub next: Rc<Node>
}

fn process(node: &mut Rc<Node>) {
    if let &mut n = node {
        process(&mut n.next)
    }
}

fn main() {
    let mut root = Rc<Node>(Node{ next: null })
    process(&mut root)
}
```

A `List<Rc<Node>>` field overflows the same way, indexed or looped over, with or without a
`Weak` field. These check cleanly: the same recursion taking `&Rc<Node>`, a `List<Node>`
with no `Rc` anywhere, and the `&mut` loop with no recursive call.

## Why

lldb shows `reached_by_type` and `reached_in_struct` (`births.rs:287`, `:304`, `:334`)
calling each other without end. `reached_in_struct` stops a cycle with `seen`, but
`reached_by_type`'s arm for a struct with no type arguments (`births.rs:281`) starts a new,
empty `seen`, and its `by_struct` cache is filled only when the walk returns. `Node`'s
field `Rc<Node>` leads through the type argument back to `Node`, which starts again.

Passing that `seen` on would end the recursion, but `by_struct` would then keep what a walk
cut short at a cycle found, which is less than the struct reaches when it is asked for on its
own. A set of birthplaces that is too small is a soundness hole, so the cache must hold only
complete answers.

## Where the code is

| Piece | Where |
|---|---|
| The walk over a type's handles, and the cache | `reached`, `reached_by_type`, `reached_in_struct`, `by_struct` in `crates/dz_flow/src/births.rs` |
| What added it | 914d198e, [T-0543](T-0543-two-rcs-that-cannot-hold-one.md) (D-0164) |

**Done when** the program above and the user's tree check without crashing, with a case of
each shape in `tests/flow` or the workspace corpus, and a case where a cycle must not lose a
birthplace (two structs that hold each other, one of them holding another handle).
