---
id: T-0728
title: An item of an iterator returned in self@tie is taken as in self
milestone: none
status: done
kind: bug
area: flow
---

Found adding iterators to the cgltf binding (`dazzle-lang/cgltf`, 2026-12-16). A view
struct whose method returns another view, `-> Items in self@s`, cannot hand out what that
view steps through: the item is taken as in `self`'s own bytes, not in the memory the tie
`@s` names, and is refused with `DZ0414`. Spec §6.7 says "a path ending in a tie is the
memory that tie names, whatever the type", so `Items in self@s` is tied to the `Store`, and
`get(&mut self) -> Item in self@s` on it gives an item in the `Store` too.

```dazzle
pub struct Store {
    pub n: usize = 3
}

pub view struct Item {
    m: &Store
    tie @s = m
    pub Item(s: &Store into @s) { m = s }
}

pub view struct Items {
    m:  &Store
    at: usize = 0
    tie @s = m
    pub Items(s: &Store into @s) { m = s }
}

impl Iterate for Items {
    type Item = Item
    fn valid(&self) -> bool { return at < m.n }
    fn get(&mut self) -> Item in self@s { return Item(m) }
    fn advance(&mut self) { at += 1 }
}

pub view struct Holder {
    m: &Store
    tie @s = m
    pub Holder(s: &Store into @s) { m = s }

    pub fn items(&self) -> Items in self@s {
        return Items(m)
    }

    pub fn first(&self) -> Item? in self@s {
        for i in self.items() {
            return i   // DZ0414: this points into `self`, and the signature says `in self@s`
        }
        return none
    }

    pub fn first_by_local(&self) -> Item? in self@s {
        let mut it = self.items()
        if it.valid() {
            return it.get()   // DZ0414, the same
        }
        return none
    }
}
```

No iterator is needed: returning what a method of `self` gives back is refused the same way.

```dazzle
    fn item(&self) -> Item in self@s {
        return Item(m)
    }

    pub fn first_item(&self) -> Item? in self@s {
        return self.item()   // DZ0414: this points into `self`, and the signature says `in self@s`
    }
```

Two things are wrong:

- The item's place. `it`'s tie `@s` comes from a call `in self@s`, so it is the `Store`; the
  check reads it as `self`.
- The message. With `in self@s@*` written instead, the program is still refused, and the
  message quotes the signature as `in self@s`, dropping the `@*`.

The cgltf binding works around it: `Node::find_child` steps through a node's children by
index through cgltf's pointers instead of `children()`, which a program using the binding
could not do. Any program with a view of views, as a game's own scene or ECS wrappers are,
meets it the first time it writes a `find` over its own iterator.

## Done (2026-12-16)

The item's place: a call's result `in self@s`, where `@s` is a view field's tie, goes through
`through_view_field`, which stands what the receiver's field views for the path. For a local
view struct built from a literal that is known. For a parameter, `self` in `Holder`'s
methods, the state holds only the parameter viewing itself, so the result was taken as all of
`self`, outside `self@s`. Where the input views only itself, `through_view_field` now gives
nothing and the path stands as the place, `self.m`, which is the body's own `in self@s`. A
caller that keeps the item past the store is still refused (`DZ0413`), and a result in
another holder's tie still `DZ0414`, now said as `other@s`, not `other`.

The message: `InvalidReturn` carries whether each `in` was written `@*`, and the report
quotes it as written.

`tests/flow/view_of_views_result.dz`: the task's three shapes and `in self@s@*` accepted; a
result in another `Holder`'s tie refused with `in self@s` and with `in self@s@*`, and an item
kept past its store refused. `cargo test -p dz_flow -p dz_driver` passes.

## Where the code is

| What | Where |
|---|---|
| The `in` check of a return, `DZ0414` | `crates/dz_flow/src/ties/body.rs`, `crates/dz_flow/src/ties/report.rs` (its help text) |
| A result `in` a view field's tie, from a parameter | `crates/dz_flow/src/ties/body.rs`, `through_view_field` |
| The rule | spec §6.7, "The body is held to its `in`"; D-0155 |
