---
id: T-0610
title: A base's fields are not in scope bare in the derived type's impl blocks
milestone: none
status: open
kind: bug
area: resolve
---

Spec §7.3: "A base's fields and methods are the derived type's, in scope unqualified inside its
methods exactly as its own are." That holds in a method written in the struct's body, and not in
one written in an `impl` block of the struct, or in a trait's impl for it, where only
`self.id` works. A valid program is refused.

```dz
struct Plain {
    pub id: i32
}

struct Sub : Plain {
    pub x: i32
    pub fn in_body(&self) -> i32 {
        return id + x       // ok
    }
}

impl Sub {
    pub fn in_impl(&self) -> i32 {
        return id + x       // DZ0301: cannot find value `id`
    }
}

trait Show {
    fn show(&self) -> i32
}

impl Show for Sub {
    fn show(&self) -> i32 {
        return id + x       // DZ0301
    }
}
```

The struct's own field `x` is found in all three; only the base's is missing. An `impl Drop for
Sub` meets it too, the usual place a derived type's drop is written. Add the three forms to
`tests/workspace/typed/`, and a base's private field to `typeerrors/` beside T-0570's, since
the two rules are read in the same place.

| Where | |
|---|---|
| `crates/dz_resolve/` | where a method's bare names are looked up among its struct's fields (not yet located) |

Found on 2026-12-12 while fixing T-0569, whose test's `impl Drop for Named` had to write
`self.id`.
