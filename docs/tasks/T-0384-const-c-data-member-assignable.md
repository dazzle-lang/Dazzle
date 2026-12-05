---
id: T-0384
title: A const C++ data member is assignable
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r205). The importer sets `Field::read_only` for a `const` member
(or an array of `const` elements), which becomes `FieldSig::read_only`. The checker's
`require_mutable` and `require_mutable_receiver` refuse a write to a place that is, or is
part of, such a member, reached by value (`const_member`), with the new `DZ0711`
(`CONST_MEMBER_WRITE`, with its `dz explain` entry). `k.k = 4` and `&mut k.k` are refused;
`hz::ConstMember{ k: 3, v: 1 }` builds and runs in `tests/run/cpphazards`. Tested by
`const_member_assigned` and `const_member_mut_ref` in `cpp_interop_hazards_are_refused`.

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
| Assignment to a field | `crates/dz_check/src/check.rs`, `require_mutable`, `const_member`, `refuse_const_member` |

**Done when** `k.k = 4` and `&mut k.k` are refused, and `ConstMember{ k: 3, v: 1 }` still builds.
