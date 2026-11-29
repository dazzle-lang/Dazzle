---
id: T-0300
title: A function type's clauses are dropped through generic arguments, &mut, joins and trait signatures
milestone: M19
status: done
kind: bug
area: checker
---

**Found and fixed on 2026-11-29**, before adding `lends` to function types (D-0129), which
would have had the same hole as a data race. Spec §6.7, r169.

**The release `v0.2.0` has it**, checked by building the compiler from its tag: a generic
argument, a `&mut` of a slot, an `if` joining two types, an array literal, a trait
implementation's parameter and an override's were all accepted, and each program read freed
memory under AddressSanitizer, while a plain conversion was refused (`DZ0568`). The fix
ships with 0.3, with no 0.2.1, the user's call on 2026-11-29; 0.3's release notes should say
that 0.2.0 has the hole, and that a program relying on it is now refused.

`Ty`'s equality leaves out a function type's clauses and `#[main_thread]`, so that C++ types
and instances are shared. The checker used that equality where types must be the same, so
safe code could drop a clause and then read freed memory, which AddressSanitizer confirmed:

- a generic argument: `List<fn(…) kills xs@items>` assigned to `List<fn(…)>`;
- a `&mut` to a function slot, and so a `[]mut` or `^mut` one;
- the arms of an `if` or `switch`, and the elements of an array literal, which took the first
  one's type;
- a trait implementation's or an override's parameter and result types;
- a generic implementation's pattern.

## Where the code is

| Piece | Location |
|---|---|
| Whether two equal types promise the same | `same_clauses` in `crates/dz_hir/src/ty.rs`, asked by `assignable` and `join` |
| Signatures | `signature_differs`, `check_override_signature` in `crates/dz_check/src/check.rs` |
| Implementation patterns | `match_ty`, `match_list` in `crates/dz_check/src/impls.rs` |
| Tests | `tests/errors/fn_clauses_through_a_generic_argument.dz`; the T-0300 cases of `tests/workspace/typed` and `typeerrors` |
