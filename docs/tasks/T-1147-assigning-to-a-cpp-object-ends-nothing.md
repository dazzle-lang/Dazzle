---
id: T-1147
title: Assigning to a C++ object does not end the references its methods gave
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Finding CT-17 of the C interop audit. With `struct Node { std::vector<int> xs; int &at(); … }`, safe code that reads freed memory:

```dz
let q = t.at()
t = c::Node()
println!("{}", q)
```

So with a returned `Node &`, through a `&mut c::Node` parameter, for an element, a field and a `Box`.

## Built

A C++ class with a destructor owns memory, for the walk of ties and for the clauses: writing over one ends what its methods gave and what refers to
its own fields, and a function that
does so to a parameter, or calls a method of it that is not `const`, says `kills t`.

## Where the code is

| What | Where |
|---|---|
| what a write ends | `moves_memory` in `crates/dz_flow/src/ties/body.rs`, `in_an_object` in `ties/body/kills.rs` |
| which types are one | `cpp_owned`, `foreign_objects` in `crates/dz_check/src/lib.rs` |
| what a clause has to name | `collect_ties` in `crates/dz_flow/src/ties.rs` |
| the tests | `tests/c_soundness/cpp/assigned_*.dz` |
