---
id: T-0779
title: A debug build links each C and C++ library as a DLL of its own, and TCC builds the Dazzle code
milestone: M15
status: done
kind: feature
area: tooling
---

**Settled (2026-12-22, the user):** a project with a CMake or C++ library never used TCC for
its debug builds (`cbuild::beyond_tcc`), and should, with each library used as it is. What
follows was tried by hand first.

**The order agreed that day**, for quick builds: this; T-0782, a library's sources in the
project's `build/`; T-0765, wrappers that compile quickly, which then move there too; T-0766,
libraries shipped built. T-0758's items 3 and 6 are what is left of an edit after this.

TCC was ruled out because its objects are ELF, which no Windows linker reads, so they cannot be
linked with a library clang or MSVC built. **A DLL is the way round it**, since TCC links one
through a `.def`: each library is a DLL, and only Dazzle's C is compiled by TCC. It is item 6 of
T-0758 taken further, and Cranelift (T-0343) needs the same split.

**One DLL a library, never all of them merged (2026-12-22, the user's point):** a binding that
ships its DLL built (T-0766) is then used as it is, with nothing linked again, and a change to
one library remakes only its own. What `dz` builds from source it links as that library's DLL. A
C++ library's DLL holds its wrappers too, and links the DLLs it uses (ImGui's SDL 2 backend uses
SDL's), so there is one SDL in the program, not two.

Tried on a copy of a game over sdl2, imgui, imgui-sdl2, imgui-opengl3, glad and stb_image
(Windows 10, clang 22): it links, runs and draws, its ImGui panel too, first with one DLL for
everything, then with three: SDL 2, ImGui with its backends and wrappers, and the small C
libraries.

| A one-line edit | Now | With TCC and the DLL |
|---|---|---|
| compile the changed file | 1.6 s | 0.08 s |
| link | 2.5 s | 0.05 s, 0.08 s with three DLLs |
| the whole build | 6.7 s | not built; about 2.8 s by the sum, about 1 s with T-0758's items 3 and 6 |

All 12 of its C files took TCC 0.31 s. A DLL took 2.0 to 2.4 s to link,
and is made again only when its library changes, or the program calls a wrapper it did not have.

**Done for Windows (r310)**, as `docs/log/tooling.md` says: an edit of that game is 2.2 to 2.5 s
by the clock. Linux is T-0783. A debugger over both halves was not tried.

## Where the code is

| What | Where |
|---|---|
| the DLLs: symbols, which share one, linking, the glue | `crates/dz/src/dlls.rs` |
| which compiler builds what, the way back | `crates/dz/src/cbuild.rs`: `c_compiler`, `beyond_tcc`, `without_dlls`, `no_dlls` |
| the wrappers, what they call back | `crates/dz/src/wrap.rs`; `crates/dz_c/src/wrap.rs` |
| where each file includes `dz_dlls.h` | `crates/dz_c/src/pieces.rs`, `prelude` |
| the tests | `tests/run/c_behind_cpp`; `crates/dz/tests/run.rs`, `the_bundled_tcc_links_a_library_s_dll_only_when_it_has_to` |
