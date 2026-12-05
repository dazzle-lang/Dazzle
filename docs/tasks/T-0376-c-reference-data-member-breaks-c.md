---
id: T-0376
title: A C++ reference data member breaks the C layout
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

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
| Fields read | `crates/dz_cppimport/src/clang.rs`, the record's fields |
| The C mirror and its size check | `crates/dz_c/src/wrap.rs`, `crates/dz_c/src/types.rs` |

**Done when** the probe's class imports, its literal is refused (DZ0710), and a class with a reference member and a constructor runs in `tests/run/cpphazards`.
