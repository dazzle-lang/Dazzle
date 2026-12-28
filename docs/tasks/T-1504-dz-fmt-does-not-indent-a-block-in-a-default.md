---
id: T-1504
title: `dz fmt` puts the lines of a block in a field's default at the margin
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-28
---

A field's default that is a block, or a closure with more than one statement, is printed over several lines, and only the first had the indentation of the declaration: the rest began at the margin. So did a
parameter's default in a method and a `const` in a struct. A declaration's line was written as one line, whatever it held.

## Where the code is

| What | Where |
|---|---|
| the line | `line` in `crates/dz_fmt/src/lib.rs` |
| the test | `tests/fmt/blocks_in_defaults.dz` |
