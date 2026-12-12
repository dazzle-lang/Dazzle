---
id: T-0592
title: The `Send` error for `Rc<i32>` names its raw-pointer field as the reason
milestone: none
status: open
kind: bug
area: tooling
---

Sending an `Rc<i32>` to another thread is refused, rightly, but the error says "its field
`m_header` holds a raw pointer". The reason a user needs is that an `Rc` is never `Send`
(§22.2), not a private field of it.

| Where | |
|---|---|
| `crates/dz_check/src/threads.rs` | the `Send` diagnostic for a type `std` marks by hand |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
