---
id: T-0967
title: TCC puts a value aligned past 16 bytes on the stack misaligned
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, B11: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23): The bundled TCC gives way to the system's C compiler for a program that uses a type aligned past
16 bytes, with a note, as it already did where the libraries were DLLs. Where no other compiler is
installed, or TCC was asked for by name, TCC builds it and the note says what it cannot do. Teaching
TCC to align a frame further would be a larger patch to a compiler that is not ours.

`tests/run/stack_over_aligned`, and `the_bundled_tcc_builds_every_c_program`.

## Where the code is

| What | Where |
|---|---|
| the choice | `crates/dz/src/cbuild.rs`, where `over_aligned` is asked |
| the types | `crates/dz/src/dlls.rs`, `over_aligned` |
