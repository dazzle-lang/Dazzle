---
id: T-0360
title: C++ nested types
milestone: M7b
status: open
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`record`, `cpp_path`, `collect_methods`)
---

**What is missing.** Probed 2026-12-05:

```cpp
class Buffer {
public:
    struct Stats { int reads = 0; int writes = 0; };
    enum class Mode { Read, Write };
    Stats stats() const;
};
```

A struct, class or enum declared inside a class is not imported. Today `stats()` is kept
with a type that names nothing and fails with DZ0801 (T-0354 fixes that by leaving it out).
Jolt nests many: `JPH::BodyCreationSettings`, `JPH::PhysicsSystem::…`, iterators. So does
ImGui's `ImGuiStorage::ImGuiStoragePair`.

**What to build.** In `record`, walk a public class's children for `StructDecl`,
`ClassDecl`, `UnionDecl` and `EnumDecl`, and import each as a declaration of its own. Its
`cpp` path is the qualified one (`pr::Buffer::Stats`), which `cpp_path` gives already, and
its Dazzle name is reached through the class, `pr::Buffer::Stats`, as a namespace's is. §3.3
resolves `::` paths, so the resolver needs the class to act as a scope for type names, as it
does for associated functions (T-0357). A nested type that is private or protected is not
imported, and a public method using one is left out with that reason.

## Where the code is

| What | Where |
|---|---|
| A class imported | `Walker::record` in `crates/dz_cppimport/src/clang.rs` |
| Its qualified C++ name | `cpp_path` in the same file |
| A class's children walked for members | `collect_methods`, `collect_fields` in the same file |
| `Type::Name` resolved | `crates/dz_resolve/src/walk.rs`, "`{owner}` has no member" |

**Done when** `tests/run/cppinterop` calls `b.stats()`, reads its fields, and passes a
`pr::Buffer::Mode::Write` to a method. A private nested type's method is in the left-out
list.
