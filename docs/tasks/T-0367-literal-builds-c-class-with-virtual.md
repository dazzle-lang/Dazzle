---
id: T-0367
title: A literal builds a C++ class with virtual functions without its vtable
milestone: M7b
status: open
kind: bug
area: interop
---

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
| A class's layout and how it lives | `crates/dz_cppimport/src/lib.rs`, `Layout` |
| A struct literal checked | `crates/dz_check/src/check.rs`, the struct literal arm |
| A constructor's wrapper | `crates/dz_c/src/wrap.rs`, `callable` |

**Done when** `tests/errors/` has the literal refused, and `tests/run/cppinterop` builds a
class with virtual functions and no constructor of its own with `Name()` and calls one.
