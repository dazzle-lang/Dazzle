---
id: T-0914
title: no signature is accepted for a function that stores a `&i32` in the caller's list
milestone: M12
status: done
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

## Done (2026-12-23)

The clause is writable (r352). `sends` allowed a parameter taken by value, and asked it of the
type alone, so a `&T` was "neither owned nor changeable", though the reference itself is given by
value, as a `&str` is, and is what the list holds. `gives_a_view` in `crates/dz_check/src/ties.rs`
allows a whole `&T` or `&[]T` parameter where it goes to something that holds views. Sent to a list
of `String`, a `&String` stays `DZ0583`: its contents are not the function's to give.
Tests: `tests/run/views_in_containers`, `tests/flow/view_sent_to_lent_list.dz`.
