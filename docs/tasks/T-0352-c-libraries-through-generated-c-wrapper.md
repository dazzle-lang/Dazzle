---
id: T-0352
title: C++ libraries through a generated C wrapper
milestone: none
status: done
kind: feature
area: interop
---

**What it is.** Dazzle's output and foreign interface are C
([D-0145](../decisions/D-0145-c-is-the-foreign-interface-and.md)). This task gives the C
output a C++ library's classes, overloads and templates back, as the user directed on
2026-12-05 ([D-0146](../decisions/D-0146-c-libraries-are-imported-through-generated.md)):
`dz` writes an `extern "C"` wrapper over everything a C++ header declares and compiles the
wrappers with a C++ compiler, and the C calls them. Spec §15.6 is what a user sees.

**Done (2026-12-05).** `examples/sdl3`'s Dear ImGui panel and `tests/run/cppinterop` build
through C and are no longer skipped. The ImGui panel was run and used: it renders, and its
sliders and tree node respond. `cppinterop` prints its expected output and is clean under
valgrind. The first build of ImGui's wrappers took 8.5 s on 16 cores, and later builds 1.7 s.

**How it works.**

- **Which headers.** The importer marks a header `cpp` when it declares something only C++
  has (a namespace, a class with methods, a scoped enum, a reference or default parameter,
  a function with a C++-mangled name, a template instance). It then clears the mark when
  the header parses as C11 anyway: libstdc++'s configuration makes `stdlib.h` declare
  `std::` names under C++. The C output never includes a `cpp` header. Its handles get
  forward tags (`struct X;`, or `union X;` for `SDL_Event`), and its constants are written
  as values.
- **Wrappers.** One translation unit per function, method and constructor, and one per
  arity where default arguments can be left out. A class gets units for its destructor and
  its default constructor, plus a unit of `static_assert`s on its layout, compiled for the
  check and never linked. Names are `dzw_<module>_<decl>_<i>…`. Only scalars, enums and
  pointers cross:
  - a reference is a pointer, and the receiver is `void* dzw_self`;
  - a class by value is a pointer to a temporary the wrapper `std::move`s from, and a
    `dzw_sink` guard destroys the husk;
  - a class result is placement-new'd into `dzw_out`;
  - a printf-like variadic is called `f(…, "%s", text)`.
- **Building.** `crates/dz/src/wrap.rs` compiles the units in parallel, with the C
  compiler's own C++ driver (`clang++` for `clang`). For a C compiler with none, such as
  TCC, it uses the C++ compiler `dz` would choose. Flags are the recipe's include dirs and
  defines at the build's optimisation level, warnings off.
  - The objects live in the per-user cache, `wrap/std-<key>/`. The key covers the compiler,
    its flags and the module.
  - A unit is rebuilt only when its text or a header it reads changes. Stamps and depfiles
    tell, as for library objects.
  - The link takes only the units whose `dzw_` names appear in the C, and goes through the
    C++ driver.
  - A unit that fails to compile is recorded beside its object (`.failed`, stamped). It is
    an error only when the C calls it: ImGui's `TextV` takes a `va_list`, which no wrapper
    passes.
- **Classes in C.** Mirrors are written in `wrap.rs`'s `define_mirror` and `arrange`.
  - The mirror has the class's size and alignment (`_Alignas` on its first member), public
    fields at their offsets, padding arrays between, and a `_Static_assert` on the size.
  - Bit-fields are written as the same declarations, with unnamed bit-fields for the gaps,
    so C's ABI places them as C++'s does.
  - A class whose move constructor is code, its own or a member's (`Layout::boxed`), is
    `{ void* dzw_obj; }` on the heap. Its fields are read at their offsets in the object.
- **Checker.** A class with a destructor (`Layout::destructs`) is `cpp_owned`: move-only,
  dropped through its destructor's wrapper, and never `trivially_copyable`. Before this,
  `List`'s `drop` skipped such elements and leaked them. Its default is its default
  constructor's wrapper.

**Limits, each an error that names T-0352, never C that does not compile:**

- A reference or pointer *returned* to a class kept on the heap. The C has no mirror of
  that object to point at.
- A bit-field of a class kept on the heap.
- A field that starts inside another, outside a union: a C struct cannot place it. The
  SysV-only case of a bit-field packed into a plain field's storage unit after it is
  placed.
- A parameter type no wrapper passes yet, such as a `va_list` or a pointer to a function
  pointer.

Still to do:

- **`clone()` through a C++ copy constructor**, for the classes D-0146 made move-only.
- **Checking on Windows with `cl.exe`.** The wrappers have been built with clang and gcc on
  Linux only. MSVC lays out bit-fields by its own rules, which `arrange`'s unit filling
  follows, but nothing has checked it.

**Where the code is**

| What | Where |
|---|---|
| Which headers are C++, layouts, bit-field widths, `destructs` and `boxed` | `crates/dz_cppimport/src/clang.rs` (`Walker::layout`, `Walker::life`, `record_fields`, `parses_as_c`) |
| `Header::cpp`, `Layout`, `FieldAt` | `crates/dz_cppimport/src/lib.rs` |
| The wrappers' text, the class mirrors, calling and dropping through them | `crates/dz_c/src/wrap.rs` |
| Calls, fields and constants of a C++ header in the lowering | `crates/dz_c/src/lower.rs` (`wrapped_call`, `field`) |
| Drop glue and defaults of a C++ class | `crates/dz_c/src/glue.rs` |
| Compiling and caching the wrappers | `crates/dz/src/wrap.rs`, `crates/dz/src/shared.rs` (`wrap_dir`) |
| Which compiler builds them, and the link | `crates/dz/src/cbuild.rs` (`cxx_of`) |
| `cpp_owned`, move-only C++ classes | `crates/dz_check/src/lib.rs` (`collect_foreign`) |
| The programs that prove it | `examples/sdl3`, `tests/run/cppinterop` |
