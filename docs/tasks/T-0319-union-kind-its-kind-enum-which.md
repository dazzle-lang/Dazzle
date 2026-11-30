---
id: T-0319
title: A union's `kind()` and its `Kind` enum, which §7.5 describes, are not built
milestone: none
status: open
kind: feature
area: check
---

Found 2026-11-29 while building D-0130's `Enum`, which looked to `kind()` as a precedent.

**Where the code is**

| Piece | Where |
|---|---|
| The promise: "`Shape::Kind` is an automatically generated enum of the variant names, so `s.kind()` gives you something cheap" | spec §7.5 |
| The only trace in the compiler: a union may not declare `kind` (`RESERVED_UNION_METHOD`) | `reserved_union_method` in `dz_check/src/lib.rs` |
| What `kind()` would mirror: every enum's `Enum`, functions written after the enum | `builtin_implements` in `dz_check/src/impls.rs`; `enum_functions` in `dz_cpp/src/lib.rs` |

**What it is.** `s.kind()` is DZ0520, "`Shape` has no method `kind`", and `Shape::Kind` is
DZ0305. The spec has said both since §18.52, and no test asks for either.

**What it would take.** Compiler work to meet the spec: a generated enum per union, a
symbol the resolver finds as `Shape::Kind`, and `kind()` typed by the checker and lowered to
the union's tag. With D-0130, the generated `Kind` is an `Enum` too, so
`Shape::Kind::variants()` lists a union's variant names. Or, if the user would rather drop
the promise, a §21 row taking it out.
