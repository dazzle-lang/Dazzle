---
id: T-0361
title: C++ fields of a template type, and function templates
milestone: M7b
status: open
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`instantiate`, `map_type`, `collect_fields`, `drop_dangling`)
---

**What is missing.** Two things, probed 2026-12-05.

1. **A field or parameter whose type is an instantiated template.** `[cpp.instantiate]`
   makes `"pr::Pair<int>" = "IntPair"` a type, and `lib::IntPair{ a: 2, b: 5 }.sum()`
   works. But a class's field `std::vector<int> numbers` was not imported, even with
   `"std::vector<int>" = "IntVec"` instantiated. The two spellings of one type may differ
   (`Decl::cpp` keeps `::std::vector<int>`, the field's canonical spelling carries the
   allocator argument), so the field's `CType::Named` names nothing and `drop_dangling`
   removes it. Since D-0147 a `std` field is left out anyway (T-0356). The case still
   matters for a library's own template, as in Jolt's `JPH::Array<JPH::BodyID> mBodies` or
   `JPH::Ref<JPH::Shape>`, and the probe did not cover that. **First write that case.**
   If it fails the same way, match an instantiation by its canonical type
   (`clang_getCanonicalType` of the `using __dz_inst_…` alias), not by its spelling.
2. **Function templates.** `template <typename T> T biggest(T a, T b)` is not imported:
   `pr::biggest(3, 9)` is DZ0305. §15.4 covers class templates only. The natural extension
   is the same table: `"pr::biggest<int>" = "biggest_i32"` writes
   `template int pr::biggest<int>(int, int);` beside the header, and imports a function by
   that name. That adds to §15.4, so it needs a §21 row. Free and member function templates
   both (`JPH::BodyInterface::CreateBody<…>` is rare, but `ImGui::` has none).

## Where the code is

| What | Where |
|---|---|
| Instantiations written and parsed | `instantiate` in `crates/dz_cppimport/src/clang.rs` |
| The spelling kept beside the name | `Decl::cpp` in `crates/dz_cppimport/src/lib.rs` (the comment near line 220) |
| A field's type mapped, and fields left out | `collect_fields`, `map_type`, `drop_dangling` in `clang.rs` |
| The manifest's table | `[cpp.instantiate]`, read in `crates/dz_project/src/lib.rs` |

**Done when**
- `tests/run/cppinterop`'s vendored `shapes` gains a class holding a field of its own
  template, instantiated in the manifest. The program reads and writes the field.
- A function template instantiated in `[cpp.instantiate]` is called by its Dazzle name.
- §15.4 and §21 say so.
