---
id: T-0384
title: A const C++ data member is assignable
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.**

```cpp
struct ConstMember { const int k; int v; int get_k() const { return k; } };
```

```dz
let mut k = hz::ConstMember{ k: 3, v: 1 }
k.k = 4       // accepted; modifying a const object is undefined in C++
```

**The fix.** The importer marks a `const` member read-only; the checker refuses assigning
it, or taking `&mut` of it, with a code of its own in the interop range (house style: what,
where, and "it is `const` in the header"). A literal may still set it, as C++'s aggregate
initialisation does.

## Where the code is

| What | Where |
|---|---|
| Fields imported | `crates/dz_cppimport/src/clang.rs` |
| Assignment to a field | `crates/dz_check/src/check.rs` |

**Done when** `k.k = 4` and `&mut k.k` are refused, and `ConstMember{ k: 3, v: 1 }` still builds.
