---
id: T-0569
title: A base's drop does not run for a derived struct that has nothing else to drop
milestone: none
status: done
kind: bug
area: codegen
---

Spec §6.5 and §7.3 say a derived struct's drop runs its own `drop`, then its fields', then each
base's. When the derived struct has no `drop` and no field that needs one, the base's `drop`
never runs: a leak of whatever the base owns, a file left open, a resource never given back.

```dz
struct Shape {
    pub id: i32
    pub virtual fn area(&self) -> i32 { return 0 }
}

impl Drop for Shape {
    fn drop(&mut self) {
        println!("drop shape {}", id)
    }
}

struct Square : Shape {
    pub side: i32
    pub override fn area(&self) -> i32 { return side * side }
}

struct Plain {
    pub id: i32
}

impl Drop for Plain {
    fn drop(&mut self) {
        println!("drop plain {}", id)
    }
}

struct Sub : Plain {
    pub x: i32
}

fn main() {
    let sh = Shape{ id: 1 }
    let sq = Square{ id: 7, side: 3 }
    let sb = Sub{ id: 9, x: 1 }
    println!("{} {} {}", sh.area(), sq.area(), sb.x)
}
```

prints `0 9 1` and `drop shape 1` only: `drop shape 7` and `drop plain 9` are missing. `Square`'s
and `Sub`'s type tables have no drop. Adding an `impl Drop for Sub` makes both drops run.

## What was done (2026-12-12)

The drop glue already ran each base's `drop` and fields after the type's own, nearest base
first. It was never written: `make_drop_glue` asks the checker's `needs_drop` first, which
answered from the struct's own `drop` and its fields alone. A polymorphic type's table took its
drop from the same answer. `needs_drop` now asks `base_has_drop` too, as `copyable` already
did, which is why such a type was already move-only and no copy of it could be dropped twice.

`tests/run/base_drop` drops a polymorphic `Square : Shape`, a `Sub : Plain` with nothing of
its own to drop, a `SubSub : Sub` two levels down, a `Named : Plain` with a drop and a field
of its own (its drop, its field's, then the base's), a `Sub` passed by value, held in a
`List` and cleared, and moved. Before, only `drop shape 1` ran of its eleven drops.

Found on the way: in `impl Drop for Named`, the base's `id` is not in scope bare, against
§7.3 (T-0610); the test writes `self.id`.

| Where | |
|---|---|
| `crates/dz_check/src/lib.rs` | `needs_drop`, which every drop decision reads; `base_has_drop` beside it |
| `crates/dz_c/src/glue.rs` | `make_drop_glue`: the own drop, the fields, then each base's, nearest first |
| `tests/run/base_drop/` | the forms, run |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
