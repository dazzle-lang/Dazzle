---
id: T-1151
title: What a method gives through a reference kept in a struct is not tied to what it refers to
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Found probing T-1147. Safe code, accepted, that reads freed memory, with no C or C++ in it:

```dz
let mut t = kept(1)
let h = Holds{ k: &mut t }
let q = h.k.at()
t = kept(2)
println!("{}", q)
```

So through a `&`, a tuple's part and an array's element, and with `t.xs.push(2)` or a write through `h.k`.

## Built

A receiver that is a reference read from a field, a tuple or an array is what it refers to, as one read from a local is.

## Where the code is

| What | Where |
|---|---|
| the receiver | `receiver_referred_to`, `may_replace`, `within_a_view` in `crates/dz_flow/src/ties/body/calls.rs` |
| the tests | `tests/flow/method_through_a_kept_reference.dz`, `tests/run/method_through_a_kept_reference`, `tests/errors/view_copy_ends_callers_memory.dz` |
