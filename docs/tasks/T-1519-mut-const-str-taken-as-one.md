---
id: T-1519
title: A &mut to a const &str is taken as one to a &str, and text that dies is put there
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-28
---

Found 2026-12-28 while building T-1492, by asking what `assignable` says of an array of `const &str`.

```dz
fn put(x: &mut &str, s: &str) kills x sends s to x {
    x = s
}

fn main() {
    let mut kept: const &str = "none"
    {
        let s = format!("a text long enough for the heap {}", 1)
        put(&mut kept, s.as_str())
    }
    let t = format!("other words that take the same place {}", 2)
    println!("{} | {}", kept, t)        // printed the words of `t` in `kept`
}
```

No `unsafe`, and it read freed memory: in 0.6 too. A `const &str` carries no tie, since nothing ends it, so once other text was in its place no
check of references looked at it again. A field `pub name: const &str`, an element of an array through a `&mut []&str`, a tuple's and an
optional's did the same, and a `const &[]T` and a `const &cstr`.

A pointer was right already: through a writable one, the two types must be each other. A `&mut` and a `&mut []T` are held to that
now, and `&mut kept` says that it is of a `const &str` whatever is wanted there, where it had read the place down to a `&str` first.

**Done 2026-12-28** (r526). `tests/errors/static_text_written_through_a_reference.dz` has six, all accepted before. `crates/dz_hir/tests/writable.rs`
asks it of every shape, a tuple, an array, an optional, a reference, a pointer and a slice of each other, for each pair of types where one
reads as the other and is not: it names 1,417 wrong ones without the change, a `&mut` slot given a read-only slice among them, and none with it.

## Where the code is

| What | Where |
|---|---|
| what a `&mut` may be taken for | `assignable` and `written_as` in `crates/dz_hir/src/ty.rs` |
| the type of a place that is lent | `lends_place` in `crates/dz_check/src/check/exprs.rs` |
