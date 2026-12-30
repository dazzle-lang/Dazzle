---
id: T-1595
title: Cranelift backend in the released dz, and CI holding it to every program
milestone: none
status: open
kind: feature
area: codegen
filed: 2026-12-30
---

Part of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), and the last of it but T-1066. The user, 2026-12-30: full support of Cranelift is in 0.7. It goes into every release once it builds the examples ([D-0221](../decisions/D-0221-cranelift-in-the-released-dz.md)).

- The feature `cranelift` of the crate `dz` is on by default, so that releases, CI and `cargo build` have it.
- `crates/dz/tests/cranelift.rs` runs in CI on each system, with nothing left in its `REFUSED` that the C backend builds.
- Every example is built by it.
