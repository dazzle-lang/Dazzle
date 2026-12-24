---
id: T-1085
title: A type's arguments are held to its parameters' bounds wherever it is named
milestone: none
status: done
kind: bug
area: generics
filed: 2026-12-24
---

GAME-28 of `docs/audit-game-2026-12-24.md`. `struct Holder<S: Send>` was given an `Rc` by a field, a
`let`, a literal, a signature or a static method with no error, and safe code moved it to another
thread. Only a call and a constructor asked a bound.

It is `DZ0531` wherever a type or a trait is named with arguments, and where a union's are inferred.
Inside signatures the question waits until the layer's `impl`s and fields are known, so `HashMap<Key,
i32>` may still be written above `impl Hash for Key`. What follows from it:

- A generic that names `Holder<T>` bounds its own `T: Send`, an `impl<T> … for Holder<T>` too.
- An `impl Drop` may write no bounds, so its parameters have the type's.
- `Self` in `trait Me : Send` is `Send`, so such a trait may name `Holder<Self>`.
- `Holder<State>::MOST`, a constant, is held to it, though the constant is the same for all.
- A trait's parameter default is checked where it is declared, and one that is `Self` where the trait
  is implemented.

Tests: `tests/errors/type_bound_not_met.dz`, `type_bound_in_a_generic.dz`, `tests/run/type_bounds`,
`named_bounds.dz` of `tests/workspace/typed`, and the end of `typeerrors`.

## Where the code is

| What | Where |
|---|---|
| Holding arguments to bounds, now or once the layer is known | `hold_to_bounds`, `check_named_generics`, `check_bounds` in `crates/dz_check/src/bounds.rs` |
| A type written, a trait written, a union's inferred arguments | `type_args` in `lower_type.rs`, `trait_args` in `instances.rs`, `variant_args` in `check/aggregates.rs` |
| `impl Drop`'s parameters | `bound_drop_params` in `bounds.rs` |
| What `Self` is where a type is named | `set_self_ty` in `lib.rs`, `impl_header` in `impls.rs` |
| `Self` of a trait that requires `Send` | `named_crosses` in `threads.rs` |
