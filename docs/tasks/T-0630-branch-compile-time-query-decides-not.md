---
id: T-0630
title: A branch a compile-time query decides is not emitted
milestone: none
status: open
kind: feature
area: codegen
---

§8.3: a condition made only of compile-time queries is folded during monomorphization, and
the branch it rules out is not emitted. Today the query is substituted, `if (true)`, and the
dead branch is still in the C for the C compiler to drop, which TCC does not. A comparison
of queries, `T::size > 4`, is folded too, which §8.3 does not list.

**Settled (2026-12-13, the user):** both branches are still checked, as Rust checks both
arms of `if cfg!(…)`; only the live one is emitted. §8.3 lists comparisons of queries.

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | `if` lowering of a folded condition |
| `docs/spec/08-generics.md`, §8.3 | the rule |
