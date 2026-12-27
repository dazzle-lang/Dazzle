---
id: T-1446
title: DZ0424 of a local's or self's fields does not name the way out
milestone: M22
status: open
kind: bug
area: flow
filed: 2026-12-27
---

Two calls of a `parallel` block that write two fields of one local, or of `self`, through closures are `DZ0424`. Of a `&mut` parameter the message says what to write in place of it, `parallel { add(&mut p.a)  add(&mut p.b) }`;
of a local and of `self` the first check speaks, and does not. Moot once T-1443 accepts them.

## Where the code is

| What | Where |
|---|---|
| what the first check says | `crates/dz_flow/src/ties/`, where `DZ0424` is made |
| what the second does | `crates/dz_flow/src/steps/ties/words.rs` |
