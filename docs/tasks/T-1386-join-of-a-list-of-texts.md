---
id: T-1386
title: `List<&str>` has no `join`
milestone: M22
status: done
kind: feature
area: std
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `join` is there for an array and a slice of texts and for a `List<String>`. On a `List<&str>` it is `DZ0520`, "implemented for `List<const &str>` and not for this type".
A text split, sorted and joined again is a `List<&str>`.

```dz
fn main() {
    let mut l = List<&str>()
    l.push("x")
    println!("{}", l.join(", "))
}
```

The implementations are in `crates/dz_project/src/std/text/join.dz`.

Done 2026-12-28 (r513), with T-0890's collections.
