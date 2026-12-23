---
id: T-0913
title: `-> &Self` in a struct's own method reaches the backend unresolved
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-22
---

Found on 2026-12-22, doing T-0910: `pub fn me(&self) -> &Self in self` in a plain struct passes `dz check`, and `dz run` says `DZ0801`, "the type SelfTy: the C backend does not build this yet".

It should be the struct's type, as `-> Self` is, or be refused by the checker.

## Done (2026-12-23)

`Self` stayed `Ty::SelfTy` in a struct's or a union's signature, and each reader was to put the
type in place itself: some did not. It is now put in place once, where the signature is made:
`finish_struct_sig` for functions, constructors and constants, `field_sig` for a field. A trait's
stays, since it is whatever implements it. So a field's `Self` is the type, as it is in a method's
signature and as the check for a type that holds itself already read it (§7.3, r351).
Test: `tests/run/self_type`.
