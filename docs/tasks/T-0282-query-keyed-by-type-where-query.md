---
id: T-0282
title: "A query keyed by type: one Query<ref ..A> over a pack, in a library"
milestone: M19
status: done
kind: design
area: concurrency
---

**Done, 2026-11-28** (D-0124, r164; log, M19). `examples/ecs` has one
`Query<view ..A: Access>` and runs its systems in a `parallel` block. The user's choices: a
library, not `std`; one query over a pack; the `&`/`&mut` spelling; no `unsafe`.

## Where the code is

| Piece | Location |
|---|---|
| Impls on references | `reference_impl` in `crates/dz_check/src/check.rs`; `impl_placement_ok` and `bounded` in `impls.rs` |
| Repetition over types and `(..R)` | `expansion`, `check_pattern`, `pack_of_tuple` in `crates/dz_check/src/check/packs.rs`; `expand_patterns` in `crates/dz_hir/src/lib.rs`; the element alias in `dz_flow/src/ties/body.rs` |
| Repeated ties, paths into a part | `tie_keys` (`dz_check/src/lib.rs`), `part_type` (`dz_check/src/ties.rs`), `normalize_each` (`dz_flow/src/ties.rs`) |
| A query's access | `crates/dz_flow/src/ties/access.rs`, from `record_parallel` |
| The proof | `examples/ecs`, `tests/run/pack_query` |
