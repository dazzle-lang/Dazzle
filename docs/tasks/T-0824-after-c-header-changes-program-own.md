---
id: T-0824
title: After a C header changes, the program's own C is not compiled again
milestone: M7b
status: open
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-61](../audit-2026-12-22.md#aud-61): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 606
