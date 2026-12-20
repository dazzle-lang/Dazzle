---
id: T-0749
title: A library's sources are built without the [cpp] of the modules its module depends on
milestone: M7b
status: done
kind: bug
area: interop
---

Found running ImGui's SDL 2 and OpenGL 3 backends (T-0742) on a real display: the program
aborted at the backend's start, "`sz_io == sizeof(ImGuiIO)` Mismatched struct layout!".
Each backend is a recipe of its own module, imgui-sdl2's and imgui-opengl3's, built against
the imgui binding's recipe with `uses`; ImGui is configured by the imgui binding's `[cpp]`,
`IMGUI_USER_CONFIG=<dzimconfig.h>` and its `c/` include dir, which keeps ImGui's asserts in
every build. Spec §15.1 says a module's `[cpp]` applies to every module that depends on it,
and it did to their generated C and the headers they import, but a library's sources got
only their own module's `[cpp]`, and `uses` gives the used recipe's include dirs and its
CMake defines, not its module's `[cpp]`. The backends' `ImGuiIO` was then laid out without
the configuration ImGui itself was built with.

A library's sources are now built with the `[cpp]` of every module their module depends on,
after its own module's and before the library's own entries. §15.1's line on how a library
is compiled says so; the rule it follows was already the spec's.

## Where the code is

| What | Where |
|---|---|
| a library's compile flags | `crates/dz/src/native.rs` `build_libraries`'s loop over `sources` |
| the rule | `docs/spec/15-c-interoperability.md` §15.1, "A library is compiled with…" |
| the test | `crates/dz/tests/run.rs` `a_library_is_built_with_the_cpp_of_what_its_module_depends_on` |
