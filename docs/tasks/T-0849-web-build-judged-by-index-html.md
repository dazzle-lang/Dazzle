---
id: T-0849
title: A web build is judged by `index.html` alone
milestone: M18
status: done
kind: bug
area: build
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-65](../audit-2026-12-22.md#aud-65): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 918
- `crates/dz/src/fresh.rs`, about line 144

Done 2026-12-23. A web build's `.js`, `.wasm` and `.data` are in its stamp, as a desktop build's DLLs
are. `a_web_build_is_judged_by_its_program_too` in `crates/dz/tests/stamp.rs`, which CI's web job runs.
