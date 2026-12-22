---
id: T-0823
title: After a C++ header changes, the old wrapper is used for good
milestone: M7b
status: open
kind: bug
area: interop
---

From the audit of 2026-12-22, [AUD-60](../audit-2026-12-22.md#aud-60): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/wrap.rs`
