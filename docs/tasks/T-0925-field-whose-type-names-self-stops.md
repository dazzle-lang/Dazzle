---
id: T-0925
title: A field whose type names Self stops the C backend
milestone: M4
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

`struct Inner { pub n: i32  pub other: Box<Self> }` checks, then stops at `error[DZ0801]: the type
SelfTy: the C backend does not build this yet`. `Box<Inner>` builds. Found while writing T-0818's
tests: `Self` in a field's type is kept as `Ty::SelfTy` in the struct's signature, which nothing
after the checker puts the type in place of.

Either a field's `Self` is the type, as it is in a method's signature, or it is refused where it is
written. Which one is a question for the user, if §7.3 does not say.

## Where the code is

- `crates/dz_check/src/lib.rs`, `field_sig` and `lower_type`.
- `crates/dz_check/src/contain.rs` already reads a field's `Self` as its type.

## Done (2026-12-23)

`Self` stayed `Ty::SelfTy` in a struct's or a union's signature, and each reader was to put the
type in place itself: some did not. It is now put in place once, where the signature is made:
`finish_struct_sig` for functions, constructors and constants, `field_sig` for a field. A trait's
stays, since it is whatever implements it. So a field's `Self` is the type, as it is in a method's
signature and as the check for a type that holds itself already read it (§7.3, r351).
Test: `tests/run/self_type`.
