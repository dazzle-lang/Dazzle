---
id: T-1149
title: A view put in a container that a view struct keeps cannot be read back
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

Found while testing T-1143. Valid, and refused:

```dz
view struct Table { pub m: HashMap<i32, &[]i32> }

fn main() {
    let a = [7, 7]
    let mut t = Table{ m: HashMap<i32, &[]i32>() }
    t.m.insert(1, a[..])                               // "this call kills `a`"
    if let &y = t.m.get(&1) { println!("{}", y[0]) }   // DZ0413
}
```

`insert` may free what the map owned, `self@items`, and here that is taken for what the struct's views point into, `a`. It
kills nothing of `a`. A map in a local is accepted. A list and a slot map in the struct are
refused the same way. It was so before T-1136.

**Done** by the fixes of 2026-12-25 and 26 to what a view struct keeps; `tests/run/list_kept_in_a_view_struct` has it. The
program above prints 7.

## Where the code is

| What | Where |
|---|---|
| a clause's path read against an argument | `invoke` in `crates/dz_flow/src/ties/body/calls.rs`, `canonical` in `ties/body/places.rs` |
| a field of a view struct | `field` in `ties/body/places.rs` |
