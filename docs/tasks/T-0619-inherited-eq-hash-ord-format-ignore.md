---
id: T-0619
title: Inherited Eq, Hash, Ord and Format ignore the derived struct's fields
milestone: none
status: done
kind: design
area: language
---

§7.3 (D-0032): "Implementations are inherited. A `Button` is `Inspect` if `UiElement` is."
For a trait that compares or describes a whole value, the inherited implementation sees only
the base's fields:

```dz
struct Vec2 { pub x: f32  pub y: f32 }   // impl Eq for Vec2 compares x and y
struct Vec3 : Vec2 { pub z: f32 }
// Vec3{x: 1, y: 2, z: 3} == Vec3{x: 1, y: 2, z: 99} is true
```

So a `HashSet<Vec3>` merges distinct values, a sort ignores `z`, and `println!` prints a
`Vec3` as a `Vec2`. Whether `Clone` is inherited is not said; if it is, a clone resets the
derived fields. Java's `equals` across subclasses has the same trouble; C# records added
`EqualityContract` for it.

**Decided, 2026-12-13, by the user:** a derived struct that adds fields does not inherit an
implementation of a trait that describes the whole value: `Eq`, `Ord`, `Hash`, `Clone` and
`Format`, which `std` marks as such, so a program's own trait of that kind can say so too.
The derived struct writes its own, `Vec2::eq(self, rhs) && z == rhs.z`, which the error's
help shows; `Clone` falls back to the language's field-by-field copy. Other traits, `Inspect`
in §7.3's example, are still inherited. Rust has no struct inheritance: each type derives or
implements its own. The marker's spelling is to be put to the user when this is built.

**To settle (the user's call):** a trait whose methods take or return `Self` (`Eq`, `Ord`,
`Hash`, `Clone`, `Format`) is not inherited, and the derived struct writes its own; or it is
inherited only by a derived struct that adds no fields. Language change: a §21 row.

**Built, 2026-12-13 (r272):** the marker is `#[not_inherited]` (the user's choice). The help's
`Vec2::eq(self, rhs)` did not resolve: a trait's method with a receiver was not reachable
through a type's path, only a type's own method was (§7.3's `Base::method(self, …)`). It now
is, on a concrete type, as part of this task, since the decision's help writes it.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/07-declarations.md`, §7.3 "Implementations are inherited" | the rule |
| `crates/dz_check/src/impls.rs`, `impls_of`, `not_inherited_from` | a base's implementations, a marked trait's skipped where the type adds fields |
| `crates/dz_resolve/src/walk.rs`, `attributes` | `#[not_inherited]`, on a trait only |
| `crates/dz_check/src/check.rs`, `not_inherited_help`, `type_trait_method_call` | the errors' help, and `Vec2::eq(self, rhs)` |
| `crates/dz_c/src/lower.rs`, `ExprKind::Cast` | `&Vec3` as `&Vec2`, a pointer cast |
| `crates/dz_project/src/std/core/` | the five marked traits |
| `tests/run/not_inherited`, `tests/workspace/typed/src/not_inherited.dz` | what is and is not inherited |
