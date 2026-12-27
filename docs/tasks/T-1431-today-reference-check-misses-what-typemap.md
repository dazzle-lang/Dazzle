---
id: T-1431
title: Today's reference check misses what a TypeMap's values free through a Weak when it is dropped
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1413), which refuses it; today's accepts it. A `TypeMap` may keep a value of any type, so putting another map in its place may run any `drop`, and
`Tag`'s frees, through a `Weak`, the text that `first` is of. Run with AddressSanitizer it ends in a heap-use-after-free, as it is and with every value on the heap.

```dz
pub struct Shelf {
    pub names: List<String>
}

pub struct Tag {
    pub shelf: Weak<Shelf>
}

impl Drop for Tag {
    fn drop(&mut self) {
        let mut c = self.shelf.clone()
        if let &mut s = c {
            s.names = List<String>()
        }
    }
}

fn main() {
    let mut shelf = Rc<Shelf>(Shelf{ names: List<String>() })
    let mut m = TypeMap()
    m.insert(Tag{ shelf: Weak<Shelf>(&shelf) })
    if let &mut s = shelf {
        s.names.push(String("a text long enough to live on the heap and not in place"))
        let first = s.names[0].as_str()
        m = TypeMap()
        println!("{}", first)
    }
}
```

The new checker closes it: `tests/steps/rc_value_freed_by_what_runs.dz`, `by_a_drop_not_named`.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/type_map_value_frees_through_a_weak.dz`.
