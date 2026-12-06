---
id: T-0259
title: Closures (D-0112, spec §7.8)
milestone: M19
status: done
kind: feature
area: language
where: see "Where the code is" below
---

Asked by the user on 2026-11-18 ("we need closures") and decided the same day: `fn(a, b) {
… }`, captures by reference worked out from use, a view never stored, typed `view fn(…)`.
Spec §7.8; the decision and its reasons are [D-0112](../decisions/D-0112-closures.md).

It was asked for so a parallel loop's body could be written inline; that became a `for` over
a parallel iterator instead (spec §22.3), so threads no longer wait on it. **First uses:**
`List::sort_by` taking a `view fn` (a plain function still converts), then iterator `map`
and `filter`. Owning closures, which may be stored or given to `spawn`, are not in it.

**Done 2026-12-06.** Built end to end, `sort_by` included; `docs/log/m19-threads.md`
("Closures") has how. Left over: a fallible function type, so a fallible closure
([T-0431](T-0431-function-type-kept-so-fn-value.md)), and iterator `map` and `filter`, which
need a type parameter inferred from a closure's result
([T-0432](T-0432-iterator-map-filter-taking-closure.md)). A closure's `#[main_thread]` needs
are counted as the function around it's.

**Where the code is.**

| Piece | Where |
|---|---|
| Parsing `fn(…) { … }` as an expression, and `starts_expr` taking `fn (` | `dz_parse/src/expr.rs`; the tree is `ExprKind::Closure` in `dz_ast/src/lib.rs` |
| One-line layout of a short closure | `dz_fmt/src/lib.rs` |
| The type: `Ty::Fn { view, .. }` | `dz_hir/src/ty.rs` |
| A closure's body: `Body.closures`, `captures`, `closure_kills`; `BodyOwner::Closure`; `ExprKind::Closure { index, env }`; `Hir::bodies_and_closures`, `Body::with_closures` | `dz_hir/src/lib.rs`, printed by `dz_hir/src/dump.rs` |
| Checking: `closure` (parameter and result types, `DZ0910`, the nested builder), `capture`, `capture_local`, `capture_written`; `Slot::Capture`, `ClosureFrame`, `CaptureSource`; a write found in `place_mutability`, not when `asking_mutability` | `dz_check/src/check.rs` |
| Captures settled after the body: `settle_captures`; `Captured`, rolled back with `Mark` | `dz_check/src/build.rs` |
| A `view fn` is a reference to ties: `points` | `dz_check/src/ties.rs`, `dz_flow/src/ties.rs` |
| A closure's signature for ties: `body_signature` (`BodyOwner::Closure`, from `fn_type_sig`) and the `env` as an aggregate | `dz_flow/src/ties/body.rs` |
| `DZ0438` (kills a capture) and `DZ0568` (kills beyond its type) | `dz_flow/src/ties/report.rs` |
| The other flow walks over a closure and its `env` | `dz_flow/src/lib.rs` (`check_body`, `unused`), `no_heap.rs`, `release.rs`, `storing.rs`, `placement.rs` |
| Instances a closure needs | `dz_mono/src/lib.rs` (`owner_sym`, `visit_body`, `called_methods`) |
| C: `dz_view_fn` | `dz_c/src/runtime.rs`, `dz_c/src/types.rs` |
| C: the lifted function, `CLOSURE_ENV`, captures read from `dz_env`, `closure`, `call_view_fn`, `coerce` (a plain fn into a `view fn`) | `dz_c/src/lower.rs` |
| Hover: `captures`, `capture_name` | `dz_lsp/src/ide.rs` |
| `sort_by` | `dz_project/src/std/collections/list.dz` |
| Tests | `tests/run/closures`, `tests/errors/closure_*.dz`, `tests/workspace/typed` and `typeerrors`, the feature matrix's `closure_captures` and `closure_writes_immutable`, `dz_lsp/tests/ide.rs` |
