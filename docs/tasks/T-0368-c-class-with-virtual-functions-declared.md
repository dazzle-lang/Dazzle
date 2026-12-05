---
id: T-0368
title: A C++ class with virtual functions declared with no value has no vtable
milestone: M7b
status: open
kind: bug
area: interop
---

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
| A struct's default, all zero for a C++ class | `crates/dz_c/src/glue.rs`, `default_except` |
| The reset wrapper, a default constructor run over a value | `crates/dz_c/src/wrap.rs`, `wrapper_reset` and the `reset_symbol` unit |
| Whether a class only a constructor makes | `crates/dz_cppimport/src/lib.rs`, `Layout::ctor_only`; `crates/dz_check/src/lib.rs`, `StructSig::ctor_only` |
| A class with no default refused where one is built | `crates/dz_check/src/lib.rs`, `no_default` and its use for `DZ0590` |

**Done when** `tests/run/cppinterop` declares a `shapes::Poly` with no value and calls a
virtual function on it, and a class with virtual functions and no default constructor
declared with no value is refused.
