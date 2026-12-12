---
id: T-0569
title: A base's drop does not run for a derived struct that has nothing else to drop
milestone: none
status: open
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

| Where | |
|---|---|
| `crates/dz_c/src/glue.rs` | `make_drop_glue`, and whatever decides a type needs a drop: it seems to ignore bases |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
