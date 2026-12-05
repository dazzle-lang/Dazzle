---
id: T-0377
title: Classes C++ cannot relocate as bytes are moved as bytes
milestone: M7b
status: open
kind: bug
area: interop
---

**Decided (the user, 2026-12-05):** yes. A class is moved as bytes only when C++ says it is trivially copyable; any other is kept on the heap and moved as a pointer, and a constructor's result is built in place. D-0146's "a class whose move is code" is amended to say so, with a §21 row. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** D-0146 keeps a class on the heap when its move is code, and moves
the rest as bytes. Two kinds slip through:

```cpp
class SelfRef { public: SelfRef() : self(this) {} SelfRef(const SelfRef& o) : n(o.n), self(this) {}
  bool ok() const { return self == this; } int n = 0; private: const SelfRef* self; };
class Pinned { public: Pinned(); Pinned(const Pinned&) = delete; Pinned(Pinned&&) = delete; ~Pinned(); bool ok() const; }; // registers `this`
```

```dz
let a = hz::SelfRef()
let b = a                 // a.ok(), b.ok(), in a List, in a field: all false
let p = hz::Pinned()
eprintln!("{}", p.ok())   // false; then abort: destroyed at an address never registered
```

A class with a user copy constructor and no destructor counts as plain data, and a deleted
move is not "move is code". Even `let p = hz::Pinned()` is built into a temporary and copied.

**The fix.** A class is moved as bytes only when C++ says it is trivially copyable
(`clang_...` has no direct query; the importer reads it from the copy and move
constructors, the destructor, and every member and base). Any other is kept on the heap and
moved as a pointer, as a class whose move is code already is. A constructor's result is
built in place, with no temporary. It amends D-0146 ("a class whose move is code"), so it
wants the user's yes; nothing else to choose.

## Where the code is

| What | Where |
|---|---|
| How a class lives (`destructs`, `boxed`) | `crates/dz_cppimport/src/clang.rs`, the layout; `Layout` in `lib.rs` |
| A constructor's call lowered | `crates/dz_c/src/lower.rs`, `wrapped_call` |

**Done when** the probes print true for every copy and move, `Pinned` is never moved, and D-0146 says which classes are kept on the heap.
