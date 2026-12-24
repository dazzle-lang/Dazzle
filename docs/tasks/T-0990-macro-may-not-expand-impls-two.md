---
id: T-0990
title: A macro may not expand to impls of two traits
milestone: M22
status: done
kind: bug
area: macros
filed: 2026-12-23
---

A `decl` macro whose expansion held `impl A for P { … }` and `impl B for P { … }` was refused: "`a` is not a method
of `B`" (`DZ0533`). What a macro writes has the place of its invocation, and an implementation was known by
its place alone, so the second took the first's. Found by the agent that built `#for` (T-0029).

**Done** (2026-12-23): it is known by its place and by its trait and type as written. Test: `tests/run/macro_impls`.

## Where the code is

| What | Where |
|---|---|
| `impl_key`, `ImplKey` | `crates/dz_check/src/impls.rs` |
| the maps by it, `impl_params` and `impl_at` | `Ctx`, `crates/dz_check/src/lib.rs` |
