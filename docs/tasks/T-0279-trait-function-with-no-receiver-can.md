---
id: T-0279
title: A trait function with no receiver can be declared but never called
milestone: M12
status: done
kind: design
area: checker
---

Found on 2026-11-28 writing T-0052's test. A trait may declare a function with no receiver,
and an `impl` may define it, but no spelling calls it:

```dz
trait Zeroed {
    fn zero() -> Self
    fn twice() -> Self { return Self::zero() }   // DZ0505: `Zeroed` has no compile-time query `zero`
}

impl Zeroed for Small { fn zero() -> Small { return Small{ v: 7 } } }

fn make<T: Zeroed>() -> T { return T::zero() }   // DZ0505: `T` has no compile-time query `zero`
let s = Small::zero()                             // DZ0305: `Small` has no member `zero`
let t = Zeroed::zero()                            // DZ0504: needs the value to call it on
```

`Self::f` and `T::f` fall through to the type queries of §5.5 (`path_type_query`), and
`Small::f` looks only at the members the type's own body declares, so an implementation's
receiverless function, and a trait's receiverless default, are unreachable. Spec §7.3 says a
function with no receiver is an associated function called through the type; §7.6 says
nothing of one declared in a trait.

**For the user:** either such a function is callable, as `T::zero()` under a bound,
`Self::zero()` in a default body and `Small::zero()` on an implementer (a language change:
§7.6 and a §21 row), or a trait refuses to declare one. A trait object already refuses a
trait with one (`DZ0801`, T-0049), so the first is static dispatch only.

## Where the code is

| Piece | Location |
|---|---|
| `Head::name` on a type parameter or `Self`, read as a type query | `path_type_query` in `crates/dz_check/src/check.rs` |
| `Type::name`, a declared type's own members only | the path-call lowering in `crates/dz_check/src/check.rs` (`DZ0305`) |
| `Trait::name` without a receiver | `DZ0504` in `crates/dz_check/src/check.rs` |

**Done 2026-11-28, r163, D-0123: callable**, the user's choice. `trait_fn_call` in
`crates/dz_check/src/check.rs` finds the function through a parameter's bounds, the trait
itself for `Self` in a default, or a concrete type's implementations, and makes a
`hir::Callee::TraitFn { trait_sym, self_ty, name, method_args }`. Monomorphization
substitutes `self_ty` and requests the implementation (`visit_body` in
`crates/dz_mono/src/lib.rs`); emission resolves it like a trait method and writes an
implementation's receiverless function with no `self` parameter (`impl_fn_head` in
`crates/dz_cpp/src/lib.rs`). The resolver leaves `Type::name` to the checker when some
trait declares `name` (`some_trait_declares` in `crates/dz_resolve/src/walk.rs`). Tests: the
`Zeroed` and `Holder` cases in `tests/run/default_bodies`, `trait_functions` in
`tests/workspace/typed`, `trait_function_without_a_type` in `tests/workspace/typeerrors`, and
`tests/errors/trait_fn_without_a_type.dz`.
