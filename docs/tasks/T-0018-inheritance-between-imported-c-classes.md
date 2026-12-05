---
id: T-0018
title: Inheritance between imported C++ classes
milestone: M7b
status: done
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`record`, `collect_methods`, `collect_fields`); `crates/dz_check/src/lib.rs` (`collect_base`); `crates/dz_c/src/wrap.rs`
---

**Rewritten 2026-12-05** for the C output. The October plan made the conversions "emit as
C++ conversions", since Dazzle emitted C++. Dazzle now emits C (D-0145) and reaches C++
through wrappers (D-0146), so every piece below goes through a wrapper or a layout.

**What is wrong.** Probed 2026-12-05:

```cpp
class Shape {
public:
    virtual ~Shape() = default;
    virtual float area() const = 0;
    float doubled() const { return area() * 2; }
    int tag = 0;
};
class Square : public Shape {
public:
    explicit Square(float s);
    float area() const override;
};
float area_of(const Shape& s);
```

- `pr::Square(3).doubled()` is DZ0520: a derived class gets none of its base's methods or
  fields (`Square` has `side`, and no `tag`).
- `pr::area_of(&sq)` is DZ0501, "expected `&Shape`, found `&Square`".
- Calling a virtual through a base pointer works: `pr::new_square(3)` returns a
  `^mut Shape`, and `s.area()` reaches `Square::area`. The call goes through the wrapper
  and C++'s own vtable.

Jolt's shapes, bodies, constraints and listeners are hierarchies, and the methods that
matter live on the base (`JPH::Shape::GetLocalBounds`, `JPH::Constraint::SetEnabled`).

## Where the code is

| What | Where |
|---|---|
| A class imported, and its members | `Walker::record`, `collect_methods`, `collect_fields` in `crates/dz_cppimport/src/clang.rs` |
| What a class is to the C output: mirrored or kept on the heap | `Layout` in `crates/dz_cppimport/src/lib.rs`; `Gen::define_mirror` in `crates/dz_c/src/wrap.rs` |
| A base named for a struct, and DZ0541 for an imported one | `collect_base` in `crates/dz_check/src/lib.rs` |
| Dazzle's own `&Derived` → `&Base` | the checker's base coercion (struct inheritance, r30) and its lowering in `crates/dz_c/src/lower.rs` |
| A wrapper over a method | `Gen::callable` in `crates/dz_c/src/wrap.rs` |

**What to build.**

1. **Record the bases.** In `record`, read each `CXCursor_CXXBaseSpecifier`: the base's
   path, whether it is public, and whether it is `virtual`. Keep them on the class's
   `Decl`.
2. **A derived class has its base's public methods and fields.** A base method called on a
   derived object goes through the base's wrapper. That wrapper takes a `Base*`, so the
   derived pointer must be converted, as in step 3. A field of the base is read at its
   offset in the derived class, `clang_Cursor_getOffsetOfField` on the derived type, and
   the mirror lays the derived class out with the base's fields in place.
3. **`&Derived` → `&Base` is a wrapper's job, not the C's.** Under single, non-virtual
   inheritance the base is at offset 0 and the pointer is unchanged. Under multiple or
   `virtual` inheritance the pointer moves by an amount only C++ knows (for a virtual base,
   only at run time). So the conversion calls a generated
   `Base* dz_w_upcast_pr_Square_pr_Shape(Square* p) { return p; }`, which C++ compiles to
   the right adjustment, or to nothing. Every base gets one, and the C optimiser inlines
   none of them across the boundary. A later step can skip the call where libclang says the
   base is first and non-virtual (`clang_getOffsetOfBase`, libclang 16 and later).
4. **Downcasts** (`&Shape` → `&Square`) are not part of this: C++ needs `dynamic_cast` and
   RTTI for them. Leave them out, and say so.
5. **A Dazzle struct deriving from an imported class** is T-0009's. This task keeps DZ0541
   for it, with the help pointing there.

**Done when** `tests/run/cppinterop`'s `shapes` has a single-inheritance pair and a
multiple-inheritance pair. A derived object calls a base method, reads a base field, and is
passed where the base is wanted. In the multiple-inheritance pair, the second base's method
sees the right `this`, which a test checks with a value that only the correct adjustment
returns.

**Done (2026-12-05).** As planned, with two departures. A base's method is not called
through the base's wrapper after an upcast: the derived class's wrapper calls it on the
derived object, `static_cast<Square*>(p)->doubled()`, and C++ moves `this` itself, which is
correct under every kind of inheritance and needs no conversion in the C. And a base's
offset is not read with `clang_getOffsetOfBase`, which is libclang 20's: each inherited
field's offset in the derived class is asked of C++, `__builtin_offsetof(Square, tag)`,
written beside the header and evaluated (`base_offsets`).

`Walker::inherit` and `inherited` (`crates/dz_cppimport/src/clang.rs`) read the public
`CXXBaseSpecifier`s, recursively, and give the class its bases' public fields and methods:
its own hide theirs, a name two bases give is dropped as C++'s ambiguity, a base reached by
two paths is not a base, and a field of a `virtual` base is left out with the reason. Their
C++ paths are `DeclKind::Struct::bases`. An abstract class has no default constructor
(`default_constructible`), since C++ cannot make one. The checker keeps the bases as
`StructSig::foreign_bases`, apart from `base`, whose fields a Dazzle struct flattens at
offset zero; `inherits_from` reads both, and `handle_upcast` refuses a C++ class, since an
`Rc`'s pointer is not moved. Lowering calls `dz_w_<lib>_<Class>_up<k>_<i>`, a wrapper per
base that is a `static_cast` (`Gen::upcast`, `up_symbol` in `crates/dz_c/src/wrap.rs`), where
a `&Square` becomes a `&Shape`. A class the C keeps on the heap is not converted: its C value
is the box, and the conversion is DZ0801.

Downcasts are not part of it, and a Dazzle struct deriving from an imported class stays
DZ0541 (T-0009). The header cache format is 11.

Tested by `tests/run/cppinterop` (`Square : Shape`, whose `doubled()` reaches `area()` through
the vtable; `Item : Named, Sized`, whose `grown()`, `size` and `size_of(&item)` read 3 only
when the pointer is moved to `Sized`) and `a_derived_class_has_its_bases_members_and_converts_to_them`
in `crates/dz_cppimport/tests/import.rs`.
