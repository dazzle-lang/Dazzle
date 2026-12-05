---
id: T-0400
title: A C++ class with an initialised const member is refused a default C++ gives it
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input.** Found 2026-12-05 by the agent that closed T-0368. Not unsafe: a valid
program is refused.

```cpp
struct Limits { const int k = 1; int used = 0; };   // no constructor declared
```

```dz
let l: hz::Limits      // DZ0590: no default; C++'s `Limits()` is fine
```

`implicit_default` decides whether C++ gives a class an implicit default constructor, and
says no for any `const` or reference member. C++ deletes it only for such a member with no
default member initialiser; `const int k = 1;` and `int& r = global;` have one.

**The fix.** In `implicit_default`, a `const` or reference field with a default member
initialiser does not stop the implicit constructor. libclang shows the initialiser as an
expression child of the `FieldDecl` cursor, which `children(f)` finds. Then
`Layout::default_ctor` is true, and T-0368's default wrapper builds the class.

## Where the code is

| What | Where |
|---|---|
| The rule | `implicit_default` in `crates/dz_cppimport/src/clang.rs`, the field loop |
| Where it is asked | `default_ctor` and `ctor_only` in the same file |
| A probe to extend | `members_and_layouts_say_what_c_must_respect` in `crates/dz_cppimport/tests/import.rs`; `tests/run/cpphazards` for the run |

**Done when** `let l: hz::Limits` builds and prints `k` as 1, and a `const` member with no
initialiser still refuses the default.
