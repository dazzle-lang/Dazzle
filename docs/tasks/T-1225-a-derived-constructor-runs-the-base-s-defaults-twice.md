---
id: T-1225
title: A derived struct's constructor runs the defaults of the base's fields twice
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

**High.** Found by the audit of ownership and memory of 2026-12-24 (MO-03). A constructor began with every field at its
default, the base's among them, then ran `: Base(…)`, which built them again, and dropped the first ones. A
default that counts, opens a file or registers something did it once for each level of the hierarchy.

**Done** (2026-12-25): where the base is built through its constructor, the fields it declares are left at zero
until that has run, and nothing is dropped. A derived constructor also does less work: nothing is built to be
thrown away. The struct's own defaults run first, as they did.

Tests: `tests/run/base_arguments`, `built_once`: three levels, a list and values that say when they are made,
and a base with no constructor, whose defaults are the derived constructor's to run. It printed `make 1`
three times before.

## Where the code is

| What | Where |
|---|---|
| what a constructor starts from | `crates/dz_c/src/lower.rs`, "A constructor builds `self` at its type's default" |
| a struct at its defaults but for some fields | `crates/dz_c/src/glue.rs`, `default_except_in` |
