---
id: T-0360
title: C++ nested types
milestone: M7b
status: done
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

**Done (2026-12-05).** `record` walks a C++ class's nested `struct`, `class`, `union` and
`enum` declarations (`Walker::nested`) with the class pushed onto `ns`, so each is a
declaration whose scope ends in the class, and whose C++ path is the class's. `cpp_path` adds
an enclosing class's segment, which also fixes the `::lo::Inner` spelling T-0354 left; one
nested in a class template names nothing. A record counts as C++'s (`is_cpp_record`) when it
is written `class`, sits in a namespace or another C++ class, or has a member only C++ has,
so a C struct's inner struct keeps C's file-scope name and a C header is never turned into a
wrapped one. Private and protected nested types go into `Walker::hidden`, and
`drop_dangling` says "which its class keeps private" for what uses one. In the resolver,
`collect_foreign` makes no namespace for a class's path: it declares classes before what
they nest, and the class's own symbol holds them in `inner`. `path_item` and
`check_members` walk `inner` through any symbol, which only imported namespaces and classes
fill.

Tested by `tests/run/cppinterop` (`Buffer::Stats` from `stats()`, `Buffer::Mode` passed to
`set_mode` and compared, `hidden()` left out), `a_type_nested_in_a_class_is_named_through_it`
in `crates/dz_cppimport/tests/import.rs`, and the T-0354 tests there and in
`crates/dz/tests/api.rs`, whose nested type is now private.
