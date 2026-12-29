---
id: T-1534
title: A constant is its number in every file that reads it
milestone: M12
status: done
kind: feature
area: backend
filed: 2026-12-28
---

**What was slow.** A `const RATE: f64 = 0.1` is a C function, `double arena__RATE(void)`, in the module's `.inst.c`, and each use in
the module's own file a call that only link-time optimisation could inline. LangArena's neural network reads one twice in its innermost
work.

**What was done.** An optimised build copies the function into each file that names it, as it does a small function (T-0523). One that
gives the address of its object, an array of constants, stays where it is: a copy would be a second object.

## Where the code is

| What | Where |
|---|---|
| Which constants are copied | `Gen::constant_by_value`, `crates/dz_c/src/lib.rs` |
| A constant's function | `Gen::constant`, `crates/dz_c/src/glue.rs` |
