---
id: T-0357
title: C++ static member functions and constants as associated items
milestone: M7b
status: done
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`collect_methods`); `crates/dz_c/src/wrap.rs`; the checker's associated functions
---

**What is missing.** Probed 2026-12-05:

```cpp
class Buffer {
public:
    static int live();                 // left out: "a static member function; Dazzle has no associated functions yet"
    static constexpr int MAX = 1024;   // left out, with no record
};
```

`pr::Buffer::live()` and `pr::Buffer::MAX` are DZ0305, "`Buffer` has no member". The
reason for leaving out the first is no longer true: Dazzle has associated functions
(`Buffer<f32>::with_capacity(8)`, spec §3, §7), and the r190 row of §15.2 says that is what
a static member function becomes. Jolt reaches much through static functions
(`JPH::Factory::sInstance`, `JPH::RegisterTypes`), and so do engine singletons.

## Where the code is

| What | Where |
|---|---|
| A static method left out | `collect_methods` in `crates/dz_cppimport/src/clang.rs`, `clang_CXXMethod_isStatic` |
| A class's members as Dazzle sees them | `Method` and `Receiver` in `crates/dz_cppimport/src/lib.rs`; `DeclKind::Struct { methods }` in `crates/dz_check/src/lib.rs` near line 1931 |
| A wrapper over a method | `Gen::callable` in `crates/dz_c/src/wrap.rs`; `Target` names a free function or a class member |
| Resolving `Type::name` | `crates/dz_resolve/src/walk.rs`, "`{owner}` has no member" |

**What to build.**

1. **Static functions.** Import a static method as a `Method` with `receiver: None` and
   `is_ctor: false`, and give the checker an associated function on the class from it. The
   wrapper calls `pr::Buffer::live(args…)`, and has no `this`. Overloads and default
   arguments follow §15.3 as for any method.
2. **Static constants.** A `static constexpr` or `static const` data member of integer,
   float or enum type, which libclang can evaluate (`clang_Cursor_Evaluate`), becomes an
   associated constant with that value, as a namespace's `constexpr` does in T-0359.
3. **Static variables.** A `static` data member that is not constant is a global
   variable, and follows T-0364's rule.

**Done when** `tests/run/cppinterop` calls a static member function (one overloaded, one
with a default argument) and reads a `static constexpr` member. A static variable is left out
with T-0359's reason, and `dz api lib::Buffer` lists the static function under the class.

**Done (2026-12-05).** `collect_methods` imports a `static` member function as a `Method`
with `receiver: None`; the resolver lists it, and the class's constants, as members of the
class's symbol, so `lib::Buffer::alive()` resolves, and the checker's associated call
reaches it. Lowering takes `Callee::Assoc` on a wrapped class through `wrapped_overload`,
shared with instance methods, and the wrapper calls `::ns::Buffer::alive(args)` with no
object. `collect_consts` reads a public `static` data member: a constant of a number, `bool`
or enum type that `clang_Cursor_Evaluate` folds becomes a `StaticConst` on the class
(`DeclKind::Struct::consts`), an `AssocConst` with a `foreign` C literal that lowering
writes in place of a body; any other constant is left out as not a number, and a variable
as a global (T-0359 decides globals). `method_by_args` now chooses a C++ class's overloads
by `pick_by_args`, count and then types, as §15.3 says, since `widest(a, b)` and
`widest(a, b, c)` differ only in arity. `dz api` writes a method's receiver and lists a
class's constants with their values.

Tested by `tests/run/cppinterop` (`alive`, `widest` overloaded, `rounded` with a default,
`MAX`, `GROWTH`, `ZEROED`), `a_static_member_is_named_through_its_class` in
`crates/dz_cppimport/tests/import.rs`, and `what_a_header_left_out_is_named_with_its_reason`
in `crates/dz/tests/api.rs`, whose left-out example is now a static variable.
