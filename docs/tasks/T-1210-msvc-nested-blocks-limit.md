---
id: T-1210
title: Blocks nested too deep for MSVC
milestone: M21
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-15). A function with 123 blocks inside each other does not build
with `cl.exe`: "C1061: compiler limit: blocks nested too deeply". clang, GCC and TCC take it. T-0820 fixed an
`else if` chain that met the same limit without any nesting being written.

**Done** (2026-12-24): §16.5 says so. A message of Dazzle's own would need the checker to know how many C blocks each
construct opens, which only the C generator does, for a program nobody writes by hand.

## Where the code is

| What | Where |
|---|---|
| the limit in the spec | `docs/spec/16-code-generation.md`, §16.5 |
| a chain's blocks closed as it goes (T-0820) | `crates/dz_c/src/lower/into.rs` |
