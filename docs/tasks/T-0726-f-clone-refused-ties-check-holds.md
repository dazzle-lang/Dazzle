---
id: T-0726
title: "f(s.clone(), s) is refused: the ties check holds a clone argument as a view until the call"
milestone: none
status: done
kind: bug
area: flow
---

**Found 2026-12-16**, testing named arguments (T-0068), and on `master` before them:

```dz
fn join(a: String, b: String) -> String { … }

let s = String("hello")
join(s.clone(), s)     // DZ0413: used after the memory it points into was killed: `s`
```

Valid code refused. A clone is copied as its argument runs (spec §6.3, D-0106), and the C
does so before the next argument moves `s`. But the ties check held each argument's value
until the call, and a clone's value is the place it read: `s`. The move in the next
argument killed `s`, and the call's read of the held clone then looked like a read of
killed memory. `join(s, s.clone())`, which really does read `s` after moving it, was and
is refused, by `DZ0401`.

**Fixed**: in `call_inner`, an argument that is a clone holds no place, only the views its
value has (a clone of a `String` has none). A view passed beside a move of what it views,
`keep(&s, s)`, is still `DZ0413`. Held by `tests/flow/clone_then_move_in_one_call.dz`.

## Where the code is

| What | Where |
|---|---|
| A call's arguments, held until the call | `crates/dz_flow/src/ties/body.rs`, `call_inner` |
| Which reads are clones | `dz_hir::Body::clones`, `is_clone` |
| Test | `tests/flow/clone_then_move_in_one_call.dz` |
