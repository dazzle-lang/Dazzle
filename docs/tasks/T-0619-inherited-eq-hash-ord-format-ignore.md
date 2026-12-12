---
id: T-0619
title: Inherited Eq, Hash, Ord and Format ignore the derived struct's fields
milestone: none
status: open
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

**To settle (the user's call):** a trait whose methods take or return `Self` (`Eq`, `Ord`,
`Hash`, `Clone`, `Format`) is not inherited, and the derived struct writes its own; or it is
inherited only by a derived struct that adds no fields. Language change: a §21 row.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/07-declarations.md`, §7.3 "Implementations are inherited" | the rule |
| `crates/dz_check/src/impls.rs`, `implements` and `impls_for` | where a derived type finds its base's implementations |
