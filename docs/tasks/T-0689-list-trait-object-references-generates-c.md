---
id: T-0689
title: A List of trait-object references generates C that does not compile
milestone: none
status: open
kind: bug
area: codegen
---

Found by the roguelike (T-0138), whose look command was to gather what is on a cell, each of
its own type, as a `List<&Sight>` and describe each through the trait. The checker accepts
it, and the generated C does not compile, on any use of an element: a C error in generated
code is a compiler bug (invariant 7).

```dz
trait Named {
    fn name(&self) -> const &str
}

struct Cat {
    pub lives: i32 = 9
}

impl Named for Cat {
    fn name(&self) -> const &str {
        return "cat"
    }
}

fn main() {
    let cat = Cat{}
    let mut things = List<&Named>()
    things.push(&cat)
    for &t in things {               // should print "cat"
        println!("{}", t.name())
    }
}
```

gcc, on `SliceIter<&Named>::get`:

```
error: incompatible types when initializing type 'idx_Named__dyn *' using type 'idx_Named__dyn'
    idx_Named__dyn* dz_tr_r = (*self).m_slice.ptr[dz_index(...)];
```

`get` returns `&T`, here `&&Named`, emitted as `Named__dyn*`, a pointer to the fat pointer,
but the body's `&m_slice[m_index]` is emitted without its `&`, so it reads the element, a
`Named__dyn`, where its address is wanted. The same is met by indexing, `things[i].name()`
(`List<&Named>::index_mut`, "incompatible types when assigning to type 'idx_Named__dyn *'
from type 'idx_Named__dyn'"), and `let t = things[i]` is refused instead, `DZ0801` "a table
of `Named` for a type that does not implement it: the C backend does not build this yet". A
`&Named` as a parameter, `fn say(t: &Named)`, builds and runs. So the address of a place
whose type is a trait-object reference looks to be taken as the reference itself, as a
reborrow of `&Trait` would be.

The fix wants a `tests/run` program: a `List<&Trait>` of two types, walked with `for &t`,
indexed, and an element copied out into a `let`, with the C built warning-clean by clang and
gcc. If T-0644 lands first, the program is spelled `List<&dyn Named>`.

The game describes each thing on a cell through a function taking `&Sight`, one call each,
with a comment naming this task (`examples/roguelike/game/src/describe.dz`).

## Where the code is

| Piece | Location |
|---|---|
| Trait objects in C: the fat pointer `T__dyn`, the tables | `crates/dz_c/src/dyns.rs` (`trait_object`, `vtable`) |
| `&place` of a trait-object-typed place, where the `&` goes missing | `crates/dz_c`'s expression lowering of `AddrOf`, beside `dyns.rs`'s reborrow of a `&Trait` |
| The refusal of `let t = things[i]` | `DZ0801` "a table of … for a type that does not implement it", `crates/dz_c/src/dyns.rs` |
