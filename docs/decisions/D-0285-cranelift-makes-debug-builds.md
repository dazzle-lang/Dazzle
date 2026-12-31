---
id: D-0285
title: Cranelift makes debug builds, and C the rest
status: decided
---

**Decided by the user, 2026-12-31** ("yes, make cranelift the default for debug builds"): a debug build that names no backend is made by
Cranelift, and a release build through C (T-1606).

Measured on Windows (T-1065), programs that Cranelift compiles run in 0.25 to 0.51 of the time that TCC's do, and `dz dev` reloads a bit sooner.
clang's release code is 3 to 6 times as fast as Cranelift's, so release builds stay with C.

What follows from it:

- **A build that says something of C is made through C**: `--backend c`, `--cc`, `DZ_CC`, `[build] cc`, `DZ_CFLAGS`, `DZ_LDFLAGS`,
  `--no-line-directives`. Who names a compiler wants that compiler.
- **What Cranelift cannot build is built through C**, and a note says why, once. It is an error only where `--backend cranelift` asked for it.
- **The program is in `build/c/bin/`** whichever made it, so that a script or a debugger's settings that name it go on working.
- Web pages, libraries for other languages, `dz test`, `dz bench` and profiled programs are C's.
- A debugger shows no lines of a program that Cranelift made until T-1063: `--backend c` until then.

It holds in a `dz` that has Cranelift in it, which a released one has with T-1595.
