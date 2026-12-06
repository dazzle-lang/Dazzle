---
id: T-0432
title: Iterator map and filter, taking a closure
milestone: M12
status: done
kind: feature
area: std
where: `crates/dz_project/src/std/core/iterate.dz` (`Iterate`, `Iterable`), `crates/dz_project/src/std/collections/indexed.dz` (`Indexed`, the adaptor to copy); `crates/dz_check/src/check.rs` `fn closure` (a closure's result type) and `fn unify` (a type parameter inferred from an argument)
---

Left from [T-0259](T-0259-closures-for-parallel-loop-bodies-first.md) on 2026-12-06, which
named iterator `map` and `filter` as closures' first uses after `List::sort_by`. Closures are
built; these are not, for two reasons.

**The checker cannot yet infer a type parameter from a closure's result.** `fn map<U>(self,
f: view fn(Item) -> U) -> Map<Self, U>`, called as `it.map(fn(x) { return x * 2 })`, needs `U`
from the closure's body. Today a closure's result comes from what it is written with or what
its expected type says, and an expected `-> U` with `U` not yet bound gives it nothing. The
fix: when the expected `view fn` type's result holds a type parameter the call has not bound,
check the closure's parameters from the expected type as now, take its result from its
body's `return`s (each the same type, as a function's are), and unify that into the call's
bindings before the rest of the arguments are checked. A closure with no `return` value is
`void`.

**The adaptors themselves.** `Map<I, U>` and `Filter<I>`, view structs holding the iterator
and the `view fn`, written as `Indexed` is, each an `Iterate`: `Filter`'s `valid` skips
ahead until the closure keeps an item. They are views, so a `for` over `xs.iter().map(…)`
works and storing one in a non-view struct is the error any view gives (spec §6.7, §7.8).
The method names and that they hang off `Iterate` as default methods, as `indexed` hangs off
`Iterable`, follow what is there; no other adaptor (`fold`, `collect`, …) is in this task.
Spec §14 lists std's API: add the two there, with a §21 row, since they are new library
API a program spells.

**Tests.** A run fixture mapping and filtering a `List` in a `for`, including a closure that
captures a local; a `typed/` case for `U` inferred from a closure.

**Done 2026-12-06 (r214).** `map` and `filter` hang off `Iterable`, as `indexed` does, since a
method has no by-value receiver to move an iterator into an adaptor; an iterator is handed to
`Map(it, f)` and `Filter(it, keep)`. `U` is read off a closure's `return`s in `solve_call`.
A trait's associated type may head a path, `Iter::Item`, which the methods' signatures need.
Tests: `tests/run/iterator_adaptors`, `adaptors_type_check` in `typed/`.

## Where the code is

| Piece | Where |
|---|---|
| The adaptors | `Map` in `crates/dz_project/src/std/collections/mapped.dz`, `Filter` in `filtered.dz`; listed in `STD_SOURCES`, `crates/dz_project/src/lib.rs` |
| `xs.map(f)`, `xs.filter(keep)` | `Iterable` in `crates/dz_project/src/std/core/iterate.dz` |
| A closure's result read off its body in a generic call | `Checker::solve_call` (the closure pass), `closure_ret_from_body` and `body_returns` in `Checker::closure` and the `Return` arm, `crates/dz_check/src/check.rs` |
| An associated type heading a path in its trait | the `ItemKind::Trait` arm of the walk, `generic_spans`, `crates/dz_resolve/src/walk.rs` |

