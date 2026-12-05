---
id: T-0368
title: A C++ class with virtual functions declared with no value has no vtable
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r205). `Layout::constructs` is set for a class that is no C++ POD
(a vtable, a constructor, a member's initialiser, or holding such a class), and
`Layout::default_ctor` is now right for a class that declares no constructor
(`implicit_default`). For such a class with a default constructor, a wrapper
`dzw_…_default_N(void* p, const void* where)` runs `::new (p) T()` (or `new T()` into the box
of a class kept on the heap) in `dzw_guard`, and `default_except` calls it over the zeroed
value, so a declaration with no value, a Dazzle struct's field left to its default, and
`List::resize` all get the vtable and the initialisers; a POD stays all zero. One with none,
an abstract class or one with a member that has no default, is `StructSig::no_default`, so
`let a: hz::Abstract` is DZ0590, with a help of its own for an imported class. The probes:
a6, a6c, a6d print `f 7`; a6b `42 16` (a private initialiser and `WithDefaults`'s); a7b is
refused; f5b and f5c panic, naming `hz::ThrowsDefault`, with no location; and
a class kept on the heap with a default constructor, all-zero null before, is made on the
heap. A literal is unchanged: `WithDefaults{ used: 1 }` still has `cap` 0, which is T-0375's
question for the user. Tested by `blank` in `tests/run/cppinterop`, `defaults` and
`THROWS_IN_DEFAULT_LET` in `tests/run/cpphazards`, `abstract_no_value` in
`cpp_interop_hazards_are_refused`, and `members_and_layouts_say_what_c_must_respect`.

**What is wrong.** A binding of an imported C++ class declared with no value takes the
class's default, which the C output makes all zero (`dz_default__T` is a `memset`, spec
§15.2: "every field defaults to zero"). For a class only a constructor makes
(`Layout::ctor_only`, T-0367) that leaves out its vtable, and a virtual call then crashes,
in safe code. Found 2026-12-05, while building T-0367:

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
let mut z: pr::Poly               // accepted: `dz_default__api_pr_Poly()`, all zero
println!("{}", pr::call(&mut z))  // segmentation fault
```

T-0367 refused the literal, `pr::Poly{ x: 2 }`, and imported the implicit default
constructor, `pr::Poly()`; the default a declaration with no value takes is the same hole by
another road. What else builds a value at its default likely reaches it too, and is to be
checked: a field of a Dazzle struct whose type is the class, `List::resize`.

**The fix, as far as it is clear.** For a class with `ctor_only`, its default is its default
constructor where it has one (declared, or the implicit one T-0367 imports): `default_except`
calls that constructor's wrapper over the zeroed value, as `wrapper_reset` already does for
a moved-from class that destroys itself (`::new (p) T()`). Where it has none (an abstract
class, a member with no default constructor), it has no default, as `StructSig::no_default`
says for a class whose constructors all take arguments, and a declaration with no value is
refused, as what builds an element at its default is (`DZ0590`). Whether a declaration with
no value is refused under its own code, or `DZ0590` widened, is a wording choice for the
session; neither changes a program that works today.

## Where the code is

| What | Where |
|---|---|
| A struct's default, the default constructor for a C++ class that is no POD | `crates/dz_c/src/glue.rs`, `default_except`; `crates/dz_c/src/wrap.rs`, `wrapper_default` |
| The default and reset wrappers, a default constructor run over a value | `crates/dz_c/src/wrap.rs`, `units`, `default_symbol`, `reset_symbol` |
| Whether C++ makes a class by zeroing it, and has a default constructor | `crates/dz_cppimport/src/clang.rs`, `layout`; `Layout::constructs`, `Layout::default_ctor` in `lib.rs` |
| A class with no default refused where one is built | `crates/dz_check/src/lib.rs`, `no_default` and its use for `DZ0590` |

**Done when** `tests/run/cppinterop` declares a `shapes::Poly` with no value and calls a
virtual function on it, and a class with virtual functions and no default constructor
declared with no value is refused.
