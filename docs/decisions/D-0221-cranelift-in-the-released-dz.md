---
id: D-0221
title: Whether a released dz has the Cranelift backend in it
status: open
---

**Open: the user has not decided it.** Raised by [T-1060](../tasks/T-1060-cranelift-vertical-slice-whole-program-windows.md).

Cranelift adds 5.0 MiB to `dz`, from 20.8 to 25.8 MiB (Windows, the release profile), 24%, and 34 crates to
`Cargo.lock`. Its crates alone take two and a half minutes to build with `-j 5`. A build of all of `dz` from
nothing took 10 min 45 s without them and 10 min 39 s with them, once each on a machine with other
builds running, so the difference is within the noise and not known.

**Taken for now:** the `cranelift` feature of the crate `dz`, off by default, so releases, CI and
`cargo build` have nothing of it, and a `dz` without it says so when asked for the backend. Once it
builds C libraries (T-1061) and is worth using, it would go in every release: a feature the person
has to compile `dz` for is one nobody has.
