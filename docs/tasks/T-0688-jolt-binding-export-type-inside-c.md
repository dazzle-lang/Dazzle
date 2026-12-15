---
id: T-0688
title: "Jolt's binding: export a type inside a C++ namespace, and C++ classes with methods kept the library's"
milestone: M7b
status: done
kind: feature
area: interop
---

Split from T-0683, which made every other example library's draft check with nothing but
its review warnings (2026-12-15). Jolt's, `dz bind jolt --path examples/jolt` and `dz bind
glue --path examples/jolt`, still fail to check, for two reasons:

1. **`export` cannot name a type in a C++ namespace.** Jolt's types are `JPH::BodyID`,
   `JPH::EMotionType`, and the binding's manifest exports them by name, `"EMotionType"`,
   which `export_names` (`crates/dz_resolve/src/lib.rs`) looks up at the top of the
   dependency's scope only: 189 `DZ0301` "exports no …" in `jolt`, 52 in `glue`. Leaving
   them out instead makes each public function that names one `DZ0311` (a private
   dependency's type in a public signature). **A question for the user**, since `export`
   is the language's (spec §3.2, D-0174): may an export be a path, `export =
   ["JPH::EMotionType"]`, which dependents reach as `jolt::EMotionType` (the last segment)
   or as `jolt::JPH::EMotionType`? The first reads as the binding's own names do; the
   second keeps two namespaces' same names apart. Or does `namespaces = ["JPH"]` on the
   binding's `native` line lift them for `export` too?
2. **Jolt's math types are classes, not plain data.** `JPH::Vec3` has methods and SIMD
   storage, but its fields are numbers, so the type rule copies it as a struct of the
   binding's own (`copied` in `crates/dz/src/bind.rs`), and the conversions fail
   (`DZ0501`, "expected `Vec3`, found `Vec3`"). A C++ class with methods should stay the
   library's, exported, and a function taking one is then not "holds a pointer" but a
   class passed by value, a review question of its own wording. `ImVec2`, which has a
   constructor of its fields and one `operator[]`, is copied today and checks: decide
   whether the rule is "no methods but operators and constructors", and test both.

Done means: both Jolt drafts check with one warning per function awaiting review and
nothing else, with a case in `a_binding_is_generated_from_a_cpp_header` for each rule.

## Done (2026-12-15)

The user's answers: an export may be a path, and dependents write it whole,
`jolt::JPH::EMotionType` ("makes more sense"), spec §3.2, D-0174 rule 6, r288.

- **`export` by path** (`export_names` and `export_path`, `crates/dz_resolve/src/lib.rs`):
  the entry is walked through the dependency's namespaces, and the module gets a namespace
  symbol of its own, `JPH`, holding only what was exported through it, so every path walker
  (resolution, the checker, the editor) goes through it unchanged. `ModuleNames::exports`
  counts these for `DZ0311`.
- **`dz bind`** exports a namespaced declaration by its path and writes it so in the binding,
  `-> ui::Mode`; an enum passed by value too.
- **A C++ class with methods stays the library's** (`has_methods`): `JPH::Vec3` is exported,
  not copied, and a function taking one by value asks "is a copy of it the same value, and
  does Dazzle need its methods?". Constructors and operators do not count, so `ImVec2` is
  still copied.

Both Jolt drafts now check with their review warnings alone (7 each), as every other
example library's does; raylib's binding comes out the same. Tested in
`a_binding_is_generated_from_a_cpp_header`: the export by path, the class left the
library's, and a program on the binding that reaches `b::ui::Mode` and checks clean beside
one that writes `b::ui::area`, which was not exported, and is refused.

## Where the code is

| What | Where |
|---|---|
| the generator | `crates/dz/src/bind.rs`: `copied`, `generate`'s exports |
| how an export is looked up | `export_names`, `crates/dz_resolve/src/lib.rs` |
| the C++ test | `a_binding_is_generated_from_a_cpp_header`, `crates/dz/tests/run.rs` |
| reproduce | `python3` over `dz bind <key> --path examples/jolt --out <scratch>`, then `dz check` |
