---
id: T-1192
title: A trait's method on a type of a C++ namespace did not see its fields bare
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-20). `impl T for c::q::V { fn f(&self) -> i32 { return x } }` was `DZ0301`, though `self.x` worked and
so did a type with no namespace. The class: the walker's own reading of a type's path stopped at modules, so a type in a C++
namespace, one inside a C++ class and `Self::name` in such an `impl` were not found.

## Where the code is

| What | Where |
|---|---|
| the declaration a type's path names | `crates/dz_resolve/src/walk.rs`, `decl_by_path`, which now walks as `Resolution::path_item` does |
| the fields a method sees bare | the same file, `fields_of_type` |

**Done** (2026-12-25). The rules a member of a C type has reach such a name as they do any other (T-1180): a `const` one is not
written, a bit-field has no address, and one in a union is read in `unsafe`.

Tests: `tests/run/c_members.rs`, `a_type_in_a_cpp_namespace_has_its_fields_bare`.
