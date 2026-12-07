---
id: T-0449
title: A List of references to a struct does not compile to C
milestone: M12
status: done
kind: bug
area: codegen
---

Found by the roguelike (T-0138, "Steering by maps"), 2026-12-06. A container may hold views
since r175 (D-0136), and `List<&str>` is tested, but a `List<&Unit>` of references to a struct
checks and then fails in the C compiler, every way it is used:

```dz
struct Unit {
    pub hp: i32 = 0
}

fn strongest(units: &List<Unit>) -> List<&Unit> {
    let mut out = List<&Unit>()
    for &u in units {
        out.push(&u)
    }
    out.sort_by(fn(a, b) { return a.hp > b.hp })
    return out
}

fn main() {
    let mut units = List<Unit>()
    units.push(Unit{ hp: 3 })
    units.push(Unit{ hp: 7 })
    let order = strongest(&units)
    for &u in order {
        print!("{} ", u.hp)
    }
    let mut n = 0
    for _ in order.filter(fn(u) { return u.hp > 4 }) {
        n += 1
    }
    println!("{}", n)
}
```

gcc says, for the closures and the loop, "`a` is a pointer to pointer; did you mean to
dereference it before applying `->`": an element is a `Unit*`, a closure's parameter `&&Unit`
is a `Unit**`, and a field read through either is written `a->hp`, one `->` for any number of
references. In `std`, `SliceIter<&Unit>::get` returns `&m_slice[i]`, a `Unit**`, as a `Unit*`,
and `sort_by` passes `Unit**` where its `view fn` takes `Unit*`. So a reference to a
reference is sometimes one pointer and sometimes two.

The game keeps its foes by key (`List<Key<Actor>>`) instead, as it did before.

## Where the code is

| What | Where |
|---|---|
| A field read through a reference, `->` | `crates/dz_c/src/lower.rs`, `field` |
| `&` of a place that is a reference, folded to the reference | `lower.rs`, `ExprKind::Ref` in `expr` |
| A type's C spelling, `&&T` | `crates/dz_c/src/types.rs`, `c_ty` |
| The iterator and `sort_by` | `crates/dz_project/src/std/collections/slice_iter.dz`, `list.dz` |
| What works, `List<&str>` | `tests/run/` programs using `List<&str>` (D-0136) |
