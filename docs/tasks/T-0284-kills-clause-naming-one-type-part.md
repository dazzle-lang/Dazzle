---
id: T-0284
title: A kills clause naming one type's part is not followed through a function value (DZ0436)
milestone: M19
status: done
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

**Done 2026-12-06.** `FnKills::Known` carries `keys`, the type each keyed step of its clauses
names, by the step's span: a named function's substituted for its type arguments
(`path_expr` and `method_value` in `crates/dz_check/src/check.rs`), a written function type's
lowered (`lower_type_inner` in `lib.rs`), and substituted with the type. `fn_type_sig` gives them
to the call as `tie_keys`. Comparing two clauses (`covered`, `same_step` in
`crates/dz_hir/src/ty.rs`) compares keyed steps by those types, so a written
`fn(…) kills s@[List<i32>]@items` holds `grow<i32>`. Tests: `tests/run/keyed_parts`,
`tests/errors/fn_value_kills_own_part.dz`, `fn_value_kills_another_part.dz`.
