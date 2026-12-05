---
id: T-0284
title: A kills clause naming one type's part is not followed through a function value (DZ0436)
milestone: M19
status: open
kind: feature
area: checker
---

`let f = grow<A>`, where `grow<T>` says `kills m@[List<T>]@items`, then `f(&mut m)`, is
refused with DZ0436 ("a callee's tie path does not resolve"): a function value keeps its
clauses as written, without the types its keyed steps name. It fails closed, so it is a
limitation and not a hole (found attacking §22.8 on 2026-11-28).

## Where the code is

| Piece | Location |
|---|---|
| A function type's clauses | `FnKills::Known` (`crates/dz_hir/src/ty.rs`); `fn_type_sig` in `crates/dz_check/src/ties.rs` |
| The keys a signature carries | `tie_keys` in `crates/dz_check/src/lib.rs`; `key_at` in `crates/dz_check/src/ties.rs` |
