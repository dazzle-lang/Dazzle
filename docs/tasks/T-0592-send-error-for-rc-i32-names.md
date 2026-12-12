---
id: T-0592
title: The `Send` error for `Rc<i32>` names its raw-pointer field as the reason
milestone: none
status: done
kind: bug
area: tooling
---

Sending an `Rc<i32>` to another thread is refused, rightly, but the error says "its field
`m_header` holds a raw pointer". The reason a user needs is that an `Rc` is never `Send`
(§22.2), not a private field of it.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

`crossing_blocker` walks down to what keeps a type from crossing, and went on into an `Rc`'s
own fields, to `m_header`'s raw pointer. Outside parallel code, where a handle crosses as its
value does, it now stops at the handle, which `describe_blocker` says is an `Rc<i32>` "whose
count is not atomic, so two threads would race on it". And a field `std` keeps to itself, short
of `pub`, is left out of the path, so `Box<Base>` holding a `Holds` reads "its field `count`",
not "`m_ptr.count`" (`TypeTable::std_structs`).

| Where | |
|---|---|
| `crates/dz_check/src/threads.rs`, `crossing_blocker` | stops at a handle; leaves `std`'s fields out |
| `crates/dz_check/src/threads.rs`, `describe_blocker` | what a handle is said to be |
| `crates/dz_check/src/lib.rs`, `std_structs` | `std`'s structs |
