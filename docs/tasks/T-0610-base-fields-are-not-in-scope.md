---
id: T-0610
title: A base's fields are not in scope bare in the derived type's impl blocks
milestone: none
status: done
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

## What was done (2026-12-12)

The resolver puts a struct's fields in scope for its methods: in the struct's body, its own and
every base's, leaving to the checker which a method may read; in an `impl` block,
`fields_of_type`, its own alone. `fields_of_type` now adds the bases' as the body does: all of
them in the struct's module, the `pub` ones from a trait's `impl` written elsewhere, which §4
does not count among the struct's own methods. The checker already bound a base's `pub` and
`protected` fields for any method of the struct, and since T-0570 reports a private one as
DZ0506 with a help naming `protected`, not as "cannot find".

`typed` reads a base's `pub` and `protected` fields bare in an `impl` block, a trait's `impl`
and an `impl Drop`; `tests/errors/private_base_field_from_derived.dz` refuses a private one in
an `impl` block too. `tests/run/base_drop`'s `impl Drop for Named` reads `id` bare again.

| Where | |
|---|---|
| `crates/dz_resolve/src/walk.rs` | `fields_of_type`: an `impl` block's fields in scope; `ItemKind::Struct` in `item` for a body's |
| `crates/dz_check/src/check.rs` | where a method's `self` fields are bound, and `path_expr` for one it may not see |

Found on 2026-12-12 while fixing T-0569, whose test's `impl Drop for Named` had to write
`self.id`.
