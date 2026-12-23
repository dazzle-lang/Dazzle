---
id: T-0922
title: A C++ header that several libraries read is wrapped once for each
milestone: M15
status: done
kind: feature
area: tooling
---

Found while doing [T-0765](T-0765-c-library-wrappers-are-compiled-with.md): the ImGui example wraps
ImGui four times, once for ImGui, once for the binding's own C++, and once for each backend, since
each header includes `imgui.h`. It matters more now that each project compiles its own wrappers
([T-0921](T-0921-c-library-wrappers-are-kept-in.md)).

**Done.** `docs/log/tooling.md` says how. On the ImGui example, on Windows:

| | before | after |
|---|---|---|
| wrappers | 2,858 | 755 |
| first build | 46 to 51 s | 20 to 22 s |

## Where the code is

| What | Where |
|---|---|
| which import wraps a function | `crates/dz_c/src/wrap.rs`, `same_elsewhere` |
| what the C calls | `wrapped_symbols` there |
| what is left out of a module's wrappers | `wrapped_elsewhere` and `units` there; `crates/dz/src/wrap.rs`, `build` |
| the defines a header mentions | `crates/dz_cppimport/src/clang.rs`, `mentioned` |
| which import a class is of | `crates/dz_resolve/src/lib.rs`, `unify_foreign_types` |
| the tests | `crates/dz/tests/headers.rs`, `a_header_two_libraries_read_is_wrapped_once` and the next |
