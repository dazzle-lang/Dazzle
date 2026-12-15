---
id: T-0706
title: A C type and a Dazzle type of one name in modules of one name shared every C type built from them
milestone: none
status: done
kind: bug
area: codegen
---

Found writing raylib's binding 0.3.1 (2026-12-15). An imported header's module is named as
its library, `native = { cpp = "raylib" }` is the module `raylib`, and the binding is the
module `raylib` too. Each has a `Matrix`, so the names `dz_c` builds from a type, which
start with its module's, were one name for two types: `[2]native::Matrix` and
`[2]rl::Matrix` were both `arr2_raylib_Matrix`, and so would be an optional, a slice or a
`List` of either. `VrStereoConfig`'s `Matrix projection[2]`, converted to the binding's own
struct, gave C that compilers refuse (invariant 7): the array read as the other one.

A header module's type now builds its names from `c__` and its module, apart from every
Dazzle module's. `tests/run/c_name_clash` is the module `clash` importing the library
`clash`, each with a `Pair`, and reads an array and an optional of each; before the fix
its C did not compile.

## Where the code is

| What | Where |
|---|---|
| A type's name in C | `crates/dz_c/src/types.rs`, `mangle`, the `Ty::Named` arm |
| The test | `tests/run/c_name_clash` |
