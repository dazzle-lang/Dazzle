---
id: T-0688
title: "Jolt's binding: export a type inside a C++ namespace, and C++ classes with methods kept the library's"
milestone: M7b
status: open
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

## Where the code is

| What | Where |
|---|---|
| the generator | `crates/dz/src/bind.rs`: `copied`, `generate`'s exports |
| how an export is looked up | `export_names`, `crates/dz_resolve/src/lib.rs` |
| the C++ test | `a_binding_is_generated_from_a_cpp_header`, `crates/dz/tests/run.rs` |
| reproduce | `python3` over `dz bind <key> --path examples/jolt --out <scratch>`, then `dz check` |
