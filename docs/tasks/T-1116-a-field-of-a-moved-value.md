---
id: T-1116
title: A field assigned in a moved value made the whole value readable again
milestone: M19
status: done
kind: bug
area: flow
filed: 2026-12-24
---

Found by the random programs, 2026-12-24 (seed 61088 of 300 from 61000): `v1.v = unwrap(v1)`.

```dazzle
let mut x = Two{ n: 1, call: twice, s: String("a") }
eat(x)
x.n = 2
println!("{}", x.call(4))       // a null function: safe code crashed
```

Assigning a field cleared every mark of a move on the way to it, the whole value's too. So the other
fields were read as they were left by the move, a function or a reference null among them. In the C the
value stayed marked as gone: what was assigned was never dropped, and the field's old value, already
moved out, was dropped once more at its defaults.

It is DZ0401 now, as in Rust: a moved value is given back whole, and a moved field by assigning that
field. §6.4 says so. The cases are in `tests/flow/field_of_a_moved_value.dz`.

Filling a moved struct field by field until it is whole again could be allowed later; nothing here
stands in its way.

## Where the code is

| What | Where |
|---|---|
| The check | `check_owner_there` in `crates/dz_flow/src/lib.rs`, from `StmtKind::Assign` in `stmt` |
| What is moved, by place | `moved`, `revive`, `check_live`, there |
