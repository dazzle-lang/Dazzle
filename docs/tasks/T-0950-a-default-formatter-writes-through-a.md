---
id: T-0950
title: A default `Formatter` writes through a null pointer
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B2: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A `Formatter` at its default keeps what it is given in itself and writes nowhere,
as a panic's message does. Its default was the one that writes into a string, through a null pointer.

Every other public type of `std` with a pointer in it was looked at. `Box`, `Rc`, `Weak`, `Path`, `Error`,
`File`, the collections, `FieldInfo` and `VariantInfo` are safe at their defaults. `Mutex`, `MutexGuard`,
`Once`, `Atomic`, `Thread`, `Sender` and `Receiver` have none (`DZ0590`, `DZ0574`), and a local
`Unguarded` is refused as not followed (`DZ0436`).

## Where the code is

| What | Where |
|---|---|
| the default formatter | `crates/dz_project/src/std/core/formatter.dz`, `m_stream` |
| tests | `tests/run/std_defaults` |
