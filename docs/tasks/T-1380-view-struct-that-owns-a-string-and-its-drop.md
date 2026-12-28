---
id: T-1380
title: A view struct that owns a `String` is said to read its views when it is dropped
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. Refused, `DZ0413`, "its `drop` may read `s@text`". Nothing here has a `Drop` of the program's own: a `String`'s frees its bytes and reads no view of the struct's. Without the `String` field
it is accepted.

```dz
view struct Problem {
    pub message: String
    pub line: &str
}

fn main() {
    let mut s = String("let 1 is a long line that is on the heap")
    let p = Problem{ message: String("x"), line: s.as_str() }
    println!("{}", p.line)
    s.push_str("more")
    println!("{}", s)
}
```

**Done with T-1452**: the check over simple instructions decides, and accepts it. Held by `tests/run/right_references`.
