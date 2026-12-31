---
id: D-0221
title: Whether a released dz has the Cranelift backend in it
status: decided
---

**In every release, once it builds the examples** (the user), and it is part of 0.7 (the user, 2026-12-30): T-1595. Raised by [T-1060](../tasks/T-1060-cranelift-vertical-slice-whole-program-windows.md).

Cranelift adds 5.0 MiB to `dz`, from 20.8 to 25.8 MiB (Windows, the release profile), 24%, and 34 crates to
`Cargo.lock`. Its crates alone take two and a half minutes to build with `-j 5`. A build of all of `dz` from
nothing took 10 min 45 s without them and 10 min 39 s with them, once each on a machine with other
builds running, so the difference is within the noise and not known.

It was the `cranelift` feature of the crate `dz`, off by default, until it built the examples and C libraries
(T-1061), on each system (T-1064): a feature the person has to compile `dz` for is one nobody has. It is on by
default since T-1595, and only the `dz` in the website's playground is without it, as a page runs no machine code.
