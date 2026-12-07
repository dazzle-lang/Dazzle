---
id: T-0375
title: A literal builds C++ classes C++ would build differently
milestone: M7b
status: done
kind: bug
area: interop
---

**Done 2026-12-07 (r220).** `ctor_only` in the importer now also takes a class with a
private or protected data member, and one with a member (or an array of them) or a base that
is `ctor_only` or has no default constructor; it reads the fields of the type, so a
template's instance has its members' types bound, and an anonymous struct's or union's
members are looked at through it. The implicit default constructor was already imported for
every `ctor_only` class that declares none, so `hz::PrivateInit()` and `hz::HoldsVirtual()`
work. A literal of an imported C++ class that `constructs` but is not `ctor_only` (a member's
initialiser, its own or a member's, or a destructor) is lowered as a call of its default
wrapper, `::new (p) T()`, which value-initialises it as `T{}` does, then one store per field
it names, through the box for a class kept on the heap. A C++ class's literal is never a C
constant initialiser, since its C struct has padding between its fields. Each probe below is
refused (`DZ0710`) or prints C++'s values clean under ASan and UBSan with the checking build:
`literals 4 1 42 7` in `tests/run/cpphazards`, three more cases in
`cpp_interop_hazards_are_refused`, and five more classes in the importer's
`a_class_only_a_constructor_makes_is_marked_and_has_its_implicit_default_one`.
`tests/run/cppinterop`'s `Packed`, which has a private bit-field, is made by `Packed()` now.

**Decided (the user, 2026-12-05):** both parts, and (b) for a true aggregate with default member initialisers: its literal value-initialises it through a wrapper (`T{}`, which runs the initialisers), then sets the named fields, so `hz::WithDefaults{ used: 1 }` has `cap` 16. Spec §15.2's "every field defaults to zero" is corrected for C++ classes, with a §21 row. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** T-0367 refuses a literal of a class with a vtable, a virtual base or a
declared constructor (`ctor_only`). C++ also builds these differently from a C literal:

```cpp
struct WithDefaults { int cap = 16; int used = 0; int per_slot() const { return 64 / cap; } };
class PrivateInit { int secret = 42; public: int get() const { return secret; } };
class VirtualBase { public: virtual int f() const { return 7; } };
struct HoldsVirtual { VirtualBase inner; int n; };
class Owner { public: explicit Owner(int); ~Owner(); private: int* p; };
struct HoldsOwner { Owner o; int n; };
```

```dz
hz::WithDefaults{ used: 1 }.per_slot()     // UBSan: division by zero; cap is 0, not 16
hz::PrivateInit{}.get()                    // 0, not 42; and `hz::PrivateInit()` is DZ0503
hz::call_inner(&hz::HoldsVirtual{ n: 1 })  // UBSan: invalid vptr
hz::HoldsOwner{ n: 1 }                     // the wrapper does not compile
```

**The fix, in two parts.**

- *No input needed*: `ctor_only` (`crates/dz_cppimport/src/clang.rs`) also covers a class
  with private or protected data members (no C++ aggregate), and one with a member or base
  that is `ctor_only`, has a vtable, or has no default constructor; the implicit default
  constructor is imported wherever C++ gives one, so `hz::PrivateInit()` works.
- *Needs the user*: a true aggregate whose members have default initialisers,
  `WithDefaults`. Spec §15.2 says "every field defaults to zero, as `{}` makes it", which is
  untrue in C++ here. Either (a) refuse its literal, as for `ctor_only`, and make it with
  `hz::WithDefaults()`; or (b) a literal value-initialises it through a wrapper (`T{}`,
  which runs the initialisers) and then sets the named fields. Recommended: (b), which keeps
  `ImVec4{ x: 1, … }`-style literals of plain structs and gives C++'s values.

## Where the code is

| What | Where |
|---|---|
| A class only a constructor makes | `crates/dz_cppimport/src/clang.rs`, `ctor_only`, `implicit_default`, `default_reachable` |
| The implicit default constructor imported | `crates/dz_cppimport/src/clang.rs`, `Walker::record` |
| A literal refused (`DZ0710`) | `crates/dz_check/src/check.rs`, `struct_literal` (`sig.ctor_only`) |
| A literal lowered through the default wrapper | `crates/dz_c/src/lower.rs`, `struct_lit`; the wrapper is `wrap.rs`, `default_symbol` / `Gen::wrapper_default` |
| No C constant initialiser for a C++ class | `crates/dz_c/src/lower.rs`, `constant_struct` |
| §15.2's struct and constructor rows | `docs/spec/15-c-interoperability.md` |
| Tests | `tests/run/cpphazards` (`boundary`), `crates/dz/tests/run.rs` `cpp_interop_hazards_are_refused`, `crates/dz_cppimport/tests/import.rs` `a_class_only_a_constructor_makes_is_marked_and_has_its_implicit_default_one` |

**Done when** each probe above is refused or prints C++'s values clean under the sanitizers, and §15.2 says what a literal of an imported class does.
