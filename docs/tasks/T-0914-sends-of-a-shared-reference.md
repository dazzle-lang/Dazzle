---
id: T-0914
title: no signature is accepted for a function that stores a `&i32` in the caller's list
milestone: M12
status: open
kind: bug
area: ownership
filed: 2026-12-22
---

Found on 2026-12-22, doing T-0910:

```dazzle
fn keep(v: &mut List<&i32>, s: &i32) kills v@items {
    v.push(s)
}
```

is `DZ0421`, whose help says to write `sends s to v`. With it, it is `DZ0583`: "sends from `s`, which it neither owns nor can change". The same function over `&str` takes the clause. One of the two messages is wrong; the clause has to be writable, as `List<&T>.push` itself needs it.
