---
id: T-0323
title: The safe 'an element or nothing' is (&T)?, and ^T is left to C
milestone: M20
status: done
kind: feature
area: language
---

**Done 2026-11-30, r179** ([D-0138](../decisions/D-0138-reference-or-nothing-t-t-c.md)). Text and
slices followed, the user's call the same day: `(&str)?` and `(&[]T)?`.

Row 1 of [T-0305](T-0305-six-spellings-that-do-two-jobs.md), decided by the user on
2026-11-30: **change**, and the spelling is **`(&T)?`**, chosen over `?&T`.

**What it is.** `^T` is C's pointer, read only in `unsafe`, and it is also what a safe call
hands back for "an element, or nothing": `xs.get(i)`, `map.get(k)`, `first()`, `last()`,
`peek()`, all tied by `in` (D-0093, r90). The type does not show which, absence is `null`
for one and `none` for every other optional, and `map.get(k) or 0` is refused for an `i32`
map, since the success type is `&i32`. The review's reason for changing it: it is the one
row where the type hides whether code is safe.

**The decision.** A safe optional reference is written `(&T)?` (`(&mut T)?`), an optional
like any other: `none` for nothing, `or`, `if let` and `== none` as on every optional.
`^T` is left to C and to `unsafe`. Today `(&T)?` is an error (r90: "an optional view is a
pointer"), so nothing changes meaning. `&T?`, a reference to an optional, stays what it is.

**What it would take.**

- The checker: `(&T)?` becomes a type, tied as a returned reference is (`in self@items`),
  and the r90 rule that refuses it is reversed; r97's `T::Item?` for a reference instance
  becomes `(&T)?` rather than `^T`.
- Codegen: `(&T)?` is a nullable pointer in C++, as `^T` is today, so the generated code
  need not change shape.
- The ties walk: a `(&T)?` is a view, as the `^T` with a known tie is now.
- `std`: every safe `-> ^T in …` becomes `-> (&T)? in …` (`List`, `Deque`, `HashMap`,
  `SlotMap`, `BinaryHeap`, `String`'s `^str` results, iterators' `T::Item?`), and every
  caller in `std`, `examples/`, `tests/` and the roguelike.
- A diagnostic and a `dz fix` rewrite for a program still writing `^T` for a safe result,
  and `none` where it compares with `null`.
- D-0093 revised, a decision and a §21 row; the primer, the spec (§5.2, §5.6, §9) and the
  website's tour.

## Where the code is

| Piece | Where |
|---|---|
| `(&T)?`, `(&str)?`, `(&[]T)?` lowered as optionals; `^str`, `str?`, `^[]T` refused with fixes; shown as written | `lower_type_inner` and `type_name` in `crates/dz_check/src/lib.rs` |
| r97's `T::Item?` as `^T` (`optional_reference_as_pointer`), removed | `crates/dz_hir/src/ty.rs`, its two callers |
| `null` where one is wanted, or compared with one: the fix to `none`; the old "text is empty as `null`" rule removed; the help on a mismatch with `^T` | `ExprKind::Null` and the comparison arm in `crates/dz_check/src/check.rs`; `coerce`'s mismatch report |
| `if let &v` / `&mut v` binding the reference an optional holds | `if_let_binding`, `crates/dz_check/src/check.rs` |
| The ties walk: a lookup's `(&mut T)?` mapped to the container's entry as `^mut T` was (`view_result`); an optional reference carrying its views (`unwrapped`); never an untied pointer (`or_pointer`) | `crates/dz_flow/src/ties/body.rs`, `crates/dz_flow/src/ties.rs` |
| C++: `Opt<T&>`, a pointer, already in the runtime | `crates/dz_cpp/src/runtime.rs` |
| `std`'s 28 lookups and its text and slice results | `List`, `Deque`, `HashMap`, `SlotMap`, `BinaryHeap`, `TypeMap`, `Elements`, `StrKeys`, `Text`, `FieldInfo`, `process` |
