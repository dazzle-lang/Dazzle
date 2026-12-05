---
id: D-0147
title: What of C++'s standard library crosses into Dazzle
status: decided
revised: r201 (D-0150)
---

**Revised since, by r201 (D-0150):** a pointer to a standard library template's instance is a
handle too, named with its arguments, `^mut lib::std::vector<i32>` (§15.2).

**Decided, 2026-12-05, by the user: spec §15.2, §15.4, §15.6, r190.** Built in
[T-0356](../tasks/T-0356-c-standard-library-types-left-out.md).

**The question.** D-0146 brought C++ headers back through generated C wrappers. A C++
library's API may use the C++ standard library's types: `std::string`, `std::vector`,
`std::function`, `std::unique_ptr`. Before this decision, a function using one was left out
of the import without a word. `[cpp.instantiate]` accepted `std::vector<float>`, and gave a
type with half its members. Probing the C output on 2026-12-05 showed this. Which of these
types should Dazzle see, and how?

**The options considered.**

1. *Import them as types*, as `[cpp.instantiate]` started to. A program would hold a
   `std::string` by value and call its members.
2. *Convert at the boundary*. The wrapper turns a `std::string` parameter into a copy of a
   Dazzle `str`, and a `std::string` result into a `String`; `std::vector<T>` becomes a slice
   in and a `List<T>` out.
3. *Keep them out*, and let a program reach such a library through a small interface it
   writes.

**Decided: option 3, with two exceptions that cost nothing.**

- **A standard library type never crosses by value or by reference.** A function, method,
  constructor or field whose type uses one is left out of the import. The reason is shown
  wherever the name is looked for: the error that does not find it, `dz api`, the editor's
  hover. The help says what to do: put a function with C types in front of it.
- **A view crosses as a parameter.** `std::string_view` takes a `str`, and `std::span<T>`
  and `std::span<const T>` take `&mut []T` and `&[]T`, for a `T` that crosses. A view is a
  pointer and a length, so the wrapper builds one from Dazzle's without copying or
  allocating. As with any parameter that carries a pointer, the call is `unsafe` unless the
  recipe vouches for the library with `keeps` (§15.2). A view returned, or held in a field,
  is left out: what it points at lives as long as C++ says, which ties cannot follow.
- **A pointer to one crosses as a handle.** `std::string*` and `const std::vector<int>*`
  are handles, as a struct a C header only declares is (§18.40, D-0040): held, stored,
  passed back and compared with `null`. A program never reads inside one, copies it or
  destroys it. Its name is reached through the import's key, `lib::std::string`. `std` is
  never named bare, since that is Dazzle's own standard library (DZ0318 already refuses a
  namespace named like a dependency key).
- **`[cpp.instantiate]` refuses a `std::` template.** A library's own templates are
  instantiated as before (`JPH::Array<BodyID>`).
- **The way through is a shim the program writes.** It is a C++ file in the recipe's
  `sources`, with a header of plain functions, views and handles, which `dz` imports like any
  other. The conversion, and its copy, sit in code the programmer wrote and can see. When a
  declaration is left out because of a standard library type, the help prints that
  declaration's shim to start from.

**Why.**

- **Option 1 would bring C++'s ownership into Dazzle.** A `std::string` owns memory that
  only its destructor frees, through C++'s allocator. Dazzle could not place it in a region
  (§14), and the ties check could not follow a pointer into it: `c_str()` dangles as soon as
  the string changes. Its layout also differs between libstdc++, libc++ and MSVC's library,
  and libstdc++'s points into itself.
- **Option 2 would copy behind the program's back.** The user's condition was that it
  happen only if it costs nothing. A `std::string` owns its buffer, so making one from a
  `str` always allocates and copies.
- **Dazzle is a standalone language.** Its backends are C and, later, Cranelift (D-0145).
  Most calls into a C++ library are to functions such as `ImGui::Button`, and game libraries
  keep the standard library out of their APIs: ImGui, Jolt, raylib, SDL, Box2D. The user's
  words: "if someone wants to use those, they create a simple interface themselves".
- **Views and handles cost nothing and hold no ownership,** so they need no new rule:
  a view is a borrow, as a `str` is, and a handle is §18.40's.

**What it changes.**

- §15.2 has a row for the C++ standard library's types.
- §15.4 refuses `std::` templates, and its example now instantiates a library's own template.
- §15.6 names what is left out, and the shim.
