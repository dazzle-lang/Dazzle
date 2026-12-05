---
id: T-0376
title: A C++ reference data member breaks the C layout
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r205). The importer leaves a reference member out of the fields,
listed in `Header::skipped` with its reason (`collect_fields`), and out of
`Layout::fields` (`record_fields`), so the C struct holds its bytes as padding; `ctor_only`
is set for a class with one, and `implicit_default` already gave such a class no default
constructor. The probe's `hz::RefMember{}` is DZ0710 (its help now names a reference member
among the reasons), `let r: hz::RefMember` is DZ0590, and a class with a reference member and
a constructor, `hz::RefHolder`, runs in `tests/run/cpphazards` (its constructor listed in
`keeps`, so called in `unsafe`). The importer test is
`members_and_layouts_say_what_c_must_respect`; the refusal is `reference_member_literal` in
`cpp_interop_hazards_are_refused`.

**What is wrong.** A class with a reference member is imported with the member as
`r: &mut i32`, and the C mirror's size disagrees with C++'s, so the generated C does not
compile (a C error in generated code is a compiler bug, invariant 7):

```cpp
struct RefMember { int& r; int read() const { return r; } };
```

```dz
let r = hz::RefMember{}            // _Static_assert(sizeof(...) == 8) fails: 16 == 8
println!("{}", r.read())
```

**The fix.** The importer leaves a reference member out as opaque bytes of its size and
alignment, and marks the class `ctor_only` (a literal could not bind it; C++ has no default
constructor for it), so it is made only by a constructor the header declares.

## Where the code is

| What | Where |
|---|---|
| Fields read, a reference member left out | `crates/dz_cppimport/src/clang.rs`, `collect_fields`, `record_fields`; `ctor_only` for the class |
| The C mirror and its size check | `crates/dz_c/src/wrap.rs`, `crates/dz_c/src/types.rs` |

**Done when** the probe's class imports, its literal is refused (DZ0710), and a class with a reference member and a constructor runs in `tests/run/cpphazards`.
