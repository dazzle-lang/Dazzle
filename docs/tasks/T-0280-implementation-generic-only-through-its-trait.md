---
id: T-0280
title: An implementation generic only through its trait's arguments
milestone: none
status: open
kind: deferral
area: generics
---

Left from [T-0271](T-0271-impl-generic-only-through-its-trait.md), whose bug is closed by
refusing the shape: since 2026-11-28 `impl<T> Describe<T> for Widget`, where `T` appears in
the trait's arguments and not in the type, is `DZ0801` at the `impl`, "not supported yet".

**What supporting it would take.** Every stage finds an implementation by its receiver and
instantiates it at what the receiver's type solves its parameters to:

- the call `Describe<i64>::describe(&w)` loses `i64`: `hir::Callee::Method` has no trait
  arguments, so the checker would have to keep them, and solve them from a bound
  (`X: Describe<U>`) where they are not written;
- `TypeTable::resolve_impl` (`crates/dz_check/src/impls.rs`) would solve the impl's
  parameters from `trait_ref.args` as well as from `self_ty`;
- `want_impl` and `instantiate_impl` in `crates/dz_mono/src/lib.rs` would request one
  instance per trait argument;
- `impl_fn_name` in `crates/dz_c/src/lib.rs` already mangles the trait's arguments into
  the name, so the instances would not collide, but the non-generic emission loop must not
  emit the template once with its parameter unsolved, which is what wrote `Describe_x__…`.

Wanted for a type that implements one trait at many arguments with one body, the way
`impl<T> From<T> for Wrapper` reads in Rust. Not needed yet by anything in the repository.

## Where the code is

| Piece | Location |
|---|---|
| The refusal | `check_impl` in `crates/dz_check/src/check/conformance.rs` (DZ0801) |
| Its test | `tests/errors/impl_parameter_only_in_trait_arguments.dz` |
| Which implementation a call reaches | `TypeTable::resolve_impl` in `crates/dz_check/src/impls.rs` |
| Implementation instances | `want_impl`, `instantiate_impl` in `crates/dz_mono/src/lib.rs` |
| Naming an implementation's functions | `impl_fn_name` in `crates/dz_c/src/lib.rs` |
