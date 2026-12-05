---
id: T-0367
title: A literal builds a C++ class with virtual functions without its vtable
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r202). The importer marks a class only a constructor makes,
`Layout::ctor_only` (header cache format 19), and imports the default constructor C++ gives
one that declares none, where it is sure C++ gives one. The checker refuses a literal of
such a class with `DZ0710`, its help naming the constructor (`pr::Poly()`). That covers a
class with a constructor of its own too, so ImGui's `ImVec2` is now `imgui::ImVec2(16, 16)`
in the SDL3 example and §15. Tested by `a_class_only_a_constructor_makes_is_marked_and_has_its_implicit_default_one`
in `dz_cppimport/tests/import.rs`, `a_cpp_class_with_virtual_functions_is_not_built_with_a_literal`
in `dz/tests/run.rs` (the refusal lives there, beside DZ0705's, since a `tests/errors`
program cannot import a header), and `Poly` and `PolyMore` in `tests/run/cppinterop`. A
declaration with no value, `let p: pr::Poly`, is still all zero: T-0368.

**What is wrong.** A C++ class with virtual functions and no constructor of its own can be
built with a struct literal, and the C output writes it as one, with no vtable pointer.
Calling a virtual function on it then crashes, in safe code. Found 2026-12-05:

```cpp
namespace pr {
class Poly {
public:
    virtual int f() { return 1; }
    int x = 0;
};
inline int call(Poly& p) { return p.f(); }
}
```

```dz
let mut p = pr::Poly{ x: 2 }      // accepted: `(pr_pr_Poly){ .x = 2 }` in C
println!("{}", pr::call(&mut p))  // segmentation fault
```

C++ does not allow this: a class with virtual functions or a virtual base is not an
aggregate, so only a constructor makes one. The same holds for a class with a constructor
of its own, though there `Name(…)` is what a program reaches for anyway.

**The fix.**

1. The importer marks a class C++ builds itself: one with a virtual function, its own or a
   base's, a virtual base, or a constructor it declares (`Layout::dynamic`, or a flag on the
   struct).
2. The checker refuses a literal of such a class, with a help naming its constructor.
3. A class with virtual functions and no constructor declared has an implicit default one,
   which the importer does not import today: `Sides()` was not callable in
   `tests/run/cppinterop`. It is imported, so `pr::Poly()` works, wrapped as
   `::new (out) T()`.

## Where the code is

| What | Where |
|---|---|
| A class's constructors read | `crates/dz_cppimport/src/clang.rs`, `collect_methods` |
| Whether only a constructor makes it, and its implicit default one | `crates/dz_cppimport/src/clang.rs`, `ctor_only`, `implicit_default`, `default_reachable`; added in `Walker::record` |
| A class's layout and how it lives | `crates/dz_cppimport/src/lib.rs`, `Layout` (`ctor_only`) |
| The flag where the checker reads it | `crates/dz_check/src/lib.rs`, `StructSig::ctor_only`, set where a header's `DeclKind::Struct` becomes a `StructSig` |
| A struct literal checked | `crates/dz_check/src/check.rs`, `struct_literal` (DZ0710) |
| A constructor's wrapper | `crates/dz_c/src/wrap.rs`, `callable` (unchanged: a constructor with no parameters is `::new (dzw_out) T()`) |

**Done when** `tests/errors/` has the literal refused, and `tests/run/cppinterop` builds a
class with virtual functions and no constructor of its own with `Name()` and calls one.
