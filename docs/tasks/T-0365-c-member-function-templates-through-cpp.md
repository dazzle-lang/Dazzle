---
id: T-0365
title: C++ member function templates through [cpp.instantiate]
milestone: M7b
status: open
kind: feature
area: interop
---

**Split from T-0361 (2026-12-05)**, which built free function templates. A function
template declared inside a class, `template <class T> T get(int i) const;`, is not imported,
and nothing says so: `collect_methods` passes over a `CXCursor_FunctionTemplate` child.

**What to build.** A key naming one, `"JPH::BodyInterface::CreateBody<JPH::Shape>" =
"create_body_shape"`, imports the instance as a method of the class's Dazzle type by the
given name, with the class's receiver rules (`const` takes `&self`). The instantiation file
takes its address as for a free one (`&JPH::BodyInterface::CreateBody<JPH::Shape>`), and the
wrapper calls it on the object as it calls any method, writing the instance's spelling. A
static one is an associated function, as T-0357's are. Until then, the class's `dz api`
lists a member template among the left out, with the reason.

## Where the code is

| What | Where |
|---|---|
| Free function templates, the pattern to follow | `instantiate` and `referenced_function` in `crates/dz_cppimport/src/clang.rs`; `Walker::fn_templates` |
| A class's methods | `collect_methods` in the same file |
| A method's wrapper | `Gen::callable` in `crates/dz_c/src/wrap.rs` |

**Done when** `tests/run/cppinterop`'s `shapes` has a class with a member function template,
two of its instances named in the manifest are called as methods, and §15.4 and §21 say so.
