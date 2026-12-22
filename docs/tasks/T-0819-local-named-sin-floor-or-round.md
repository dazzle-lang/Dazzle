---
id: T-0819
title: A local named `sin`, `floor` or `round` breaks the build
milestone: M4
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-42](../audit-2026-12-22.md#aud-42): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0790 (AUD-07).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/num.rs`, about line 26
