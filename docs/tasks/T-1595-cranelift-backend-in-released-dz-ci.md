---
id: T-1595
title: Cranelift backend in the released dz, and CI holding it to every program
milestone: none
status: done
kind: feature
area: codegen
filed: 2026-12-30
---

Part of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), and the last of it but T-1066. The user, 2026-12-30: full support of Cranelift is in 0.7. It goes into every release once it builds the examples ([D-0221](../decisions/D-0221-cranelift-in-the-released-dz.md)).

- The feature `cranelift` of the crate `dz` is on by default, so that releases, CI and `cargo build` have it.
- `crates/dz/tests/cranelift.rs` runs in CI on each system.
- Every example is built by it. On Windows each is, since T-1061.

All of it is there, 2026-12-31, and a debug build uses it unless told otherwise (T-1606). The CI job `cranelift` runs it on Windows, macOS and Linux, on x86-64 and ARM, and a failure there fails the run from now on. A release's archive is tried on its own system before it is published: `tools/release.py` builds a program in debug with it, and stops where that was not made by Cranelift. On Linux and macOS the examples have not been built by it: CI does not build them on those.
