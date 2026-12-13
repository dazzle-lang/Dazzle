---
id: T-0577
title: A panic prints no stack trace in a debug build, as §9.8 and §16.4 say it does
milestone: none
status: open
kind: feature
area: runtime
---

Spec §9.8 and §16.4 say a panic prints a stack trace in a debug build. `dz run` prints the
message and the location, then aborts; the runtime's `dz_panic_at` has no trace. Either build
it or take the promise out of the spec.

| Where | |
|---|---|
| `crates/dz_c/` | the runtime's `dz_panic_at` |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

**Settled (2026-12-13, the user):** build it. A debug build's panic prints the stack, each
frame by its Dazzle function and line, always, as §9.8 and §16.4 say (Rust prints one only
with `RUST_BACKTRACE=1`).
