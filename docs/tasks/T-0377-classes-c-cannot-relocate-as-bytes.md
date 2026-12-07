---
id: T-0377
title: Classes C++ cannot relocate as bytes are moved as bytes
milestone: M7b
status: done
kind: bug
area: interop
---

**Done 2026-12-07 (r221).** `Walker::life` now sets `boxed` for every class C++ would not
call trivially copyable: a copy or move constructor or a copy or move assignment it writes, a
destructor it writes or deletes, a virtual function or base, copy and move constructors that
are all deleted, and any of these in a base or member. It was "a move constructor that is
code", which let `SelfRef` (a copy constructor of its own) and `Pinned` (nothing that moves
it) through. A class kept on the heap is built by its constructor where it stays, `new T(…)`
into its box, so a constructor's result has no temporary of the object. That widening met
what D-0146 had left "not reached yet": a reference or pointer C++ returns to such a class,
which Jolt's `system.GetBodyInterface()` and ImGui's `GetIO()` are, both of classes that
become boxed (`NonCopyable`, `ImVector` members). Dazzle reaches a boxed class through a box,
so such a result is now given one by the runtime, `dz_cpp_anchor`, which keeps one box for
each object address it is handed for the program's life (a lock and a hash table in
`dz_rt.c`): a reference held anywhere stays good, and two to one object are one box. A global
of such a class and a reference upcast to a base kept on the heap go through it too; the
upcast had used a temporary box, which a reference that outlived the block would have
outlived. What cannot cross this way is left out with its reason: a member that holds such a
class or points to one (`reaches_box`), and, in a wrapper, a pointer to a pointer to one or a
function pointer taking or giving one. Such a class is move-only in Dazzle, as one with a
destructor was. Tests: `relocated true true true true true` in `tests/run/cpphazards`, under
ASan and UBSan with the checking build (a `SelfRef` moved by a `let`, in a growing `List` and
into a field; `Pinned` moved by a `let` and in a `List`, its destructor aborting at an
address never built at; `shared_pinned()` by reference), the importer's
`a_class_is_moved_as_bytes_only_when_cpp_says_it_is_trivially_copyable`, and the Jolt and
SDL3 examples, which built and ran (the ImGui panel drawn, checked by eye).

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
| Whether a class is kept on the heap (`destructs`, `boxed`) | `crates/dz_cppimport/src/clang.rs`, `Walker::life`; `Layout` in `lib.rs` |
| A member that holds or points to one, left out | `crates/dz_cppimport/src/clang.rs`, `Walker::reaches_box`, called from `collect_fields` |
| A reference or pointer result, a global: its box | `crates/dz_c/src/wrap.rs`, `Lib::callable` and `units` (`DeclKind::Static`); `dz_cpp_anchor` in `crates/dz_c/src/runtime.rs` |
| A pointer to one nested deeper, refused in a wrapper | `crates/dz_c/src/wrap.rs`, `Lib::spell` |
| An upcast to a base kept on the heap | `crates/dz_c/src/lower.rs`, the conversion of a reference between C++ classes (`upcast`) |
| A constructor's call lowered | `crates/dz_c/src/lower.rs`, `wrapped_call` |
| Move-only in Dazzle | `crates/dz_check/src/lib.rs`, `cpp_owned` (`destructs || boxed`), unchanged |
| Tests | `tests/run/cpphazards` (`relocation`), `crates/dz_cppimport/tests/import.rs` |

**Done when** the probes print true for every copy and move, `Pinned` is never moved, and D-0146 says which classes are kept on the heap.
