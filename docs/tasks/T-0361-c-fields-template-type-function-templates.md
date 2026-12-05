---
id: T-0361
title: C++ fields of a template type, and function templates
milestone: M7b
status: done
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

**Done (2026-12-05).** Both, the member function templates split to T-0365.

1. The field case failed earlier than the task guessed: `map_type` refused a template's
   instance outright, and `drop_dangling` ran in `walk`, before `instantiate` made the
   instance's type. `map_type` now names an instance by its canonical spelling, the one
   `instantiate` gives the type it imports (`::shapes::Pair<int>`), and `adopt_handles` and
   `drop_dangling` run in `Walker::finish`, after the instantiations. A field whose
   instance is not named is left out with "a template's instance `[cpp.instantiate]` does
   not name".
2. A function template's instance: the walk records the function templates it sees
   (`fn_templates`), and a key naming one is written into the instantiation file as
   `static auto* const __dz_fn_<name> = &<key>;`, which has clang instantiate it.
   `referenced_function` finds the specialization, and `function_kind`, shared with a
   declaration, reads its parameters and result. `map_type` reads an unexposed type, the
   substituted `T`, as its canonical type. The wrapper calls the key's spelling.

The header cache format is 10. Tested by `tests/run/cppinterop` (`Span2`'s `Pair<int>`
field read and assigned, `biggest_i32` and `biggest_f64`) and
`a_template_instance_is_a_field_type_and_a_function` in
`crates/dz_cppimport/tests/import.rs`.
