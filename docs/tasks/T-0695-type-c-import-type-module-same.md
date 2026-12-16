---
id: T-0695
title: "A type of a C++ import and a type of the module of the same name get one C name: List<native::Image> in the raylib binding fails to compile"
milestone: none
status: done
kind: bug
area: codegen
---

A C error in generated code, found reviewing the raylib binding (2026-12-15). The binding is
the module `raylib`, with a type of its own, `Image`, and its private dependency `native = {
cpp = "raylib" }`, whose `Image` is the library's. `List<native::Image>()` in the binding
checks, and its C does not compile:

```
std/collections/list.dz: In function 'std_List_1_raylib_Image__as_mut_slice':
error: initialization of 'raylib_Image *' from incompatible pointer type 'struct Image *'
```

A type's C name is its module's name and its own, and the module the import makes is named
after the recipe, `raylib`, as the binding is: `native::Image` and `raylib::Image` are both
`raylib_Image`, so their instances of `List` are one. Every binding named as its library
is, raylib's and raygui's both. The binding passes its images as raylib's array instead,
which it can, an `Image` being one field (`set_window_icons`).

## Where the code is

| What | Where |
|---|---|
| A named type's mangled name | `crates/dz_c/src/types.rs`, `Gen::mangle`, the `Ty::Named` arm |
| A module's C name | `crates/dz_c/src/lib.rs`, `module_c` |
| The import's module and its name | `crates/dz_cppimport` and the driver's module graph (`dz_project`) |

## Done means

The two types get different C names, and a `tests/run` program with a module named as its
C++ dependency, a type of the same name in each and a `List` of each, builds and runs.

**Done** (2026-12-16), by T-0706, filed the day after this from the same clash met another
way (`[2]Matrix`): a type of a C header's module is mangled `c__` and its module's name since,
`c__raylib_Image` beside the binding's `raylib_Image`, so every type C builds from either is
two, a `List`'s instances among them (`std_List_1_c__clash_Pair` and `std_List_1_clash_Pair`).
`tests/run/c_name_clash`, T-0706's program of a module named as its library with a type of
the same name in each, now also holds a `List` of each, built and run on clang and gcc.
raylib's binding still passes its window icons as raylib's array, which it can.
