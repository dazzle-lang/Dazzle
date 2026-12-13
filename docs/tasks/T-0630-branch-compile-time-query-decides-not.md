---
id: T-0630
title: A branch a compile-time query decides is not emitted
milestone: none
status: done
kind: feature
area: codegen
---

§8.3: a condition made only of compile-time queries is folded during monomorphization, and
the branch it rules out is not emitted. Today the query is substituted, `if (true)`, and the
dead branch is still in the C for the C compiler to drop, which TCC does not. A comparison
of queries, `T::size > 4`, is folded too, which §8.3 does not list.

**Settled (2026-12-13, the user):** both branches are still checked, as Rust checks both
arms of `if cfg!(…)`; only the live one is emitted. §8.3 lists comparisons of queries.

**Built (2026-12-13).** An `if` whose condition `folded_cond` decides, for the instance being
lowered, emits only the branch it takes: `bool` literals and queries (`is_copyable`,
`has_drop`, `is_relocatable`, `is_trivially_copyable`, `counted_across_threads`), `!`, `&&`
and `||` of two such, and comparisons of two such or of two numbers known so (a pack's
`count`, literals). `size` and `align` are written as C's `sizeof` and `_Alignof`, with no
layout of Dazzle's own to read them from, so a comparison of them is emitted and the C compiler
folds it; §8.3 says so. Both branches are still checked, as before. `std`'s `rc_release` and
`rc_load` now hold only the count their type needs. `tests/run/folded_branches` runs it, and
`run.rs`'s `a_branch_a_compile_time_query_rules_out_is_not_emitted` reads its C;
`rc_counts_are_atomic_only_for_what_parallel_code_reaches` reads which release is emitted,
where it read the literal in the `if`.

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | `ExprKind::If` in the block lowering; `folded_cond`, `folded_number`; `type_query` |
| `docs/spec/08-generics.md`, §8.3 | the rule |
