---
id: T-0991
title: a.cmp(a) of a number makes gcc warn
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

`a.cmp(a)` where `a` is a number is `(a < a) - (a < a)` in the C, and GCC's `-Wtautological-compare` said so of
the user's line. Found by the agent that built `#for` (T-0029).

**Done** (2026-12-23): the warning is off, as the others about correct programs are (T-0972). Test:
`tests/run/quiet_c`.

## Where the code is

| What | Where |
|---|---|
| the warnings turned off | `crates/dz/src/cbuild.rs` |
