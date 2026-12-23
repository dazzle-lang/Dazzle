---
id: T-0774
title: A C++ header is read with a libclang older than Visual Studio's headers accept
milestone: M7b
status: done
kind: bug
area: interop
filed: 2026-12-22
---

Found 2026-12-22. On Windows with LLVM 21 in `C:/LLVM` and Visual Studio 18 (MSVC 14.52),
`dz check tests/run/cppinterop` is refused with `DZ0702`: Microsoft's `yvals_core.h` says
`STL1000: Unexpected compiler version, expected Clang 22 or newer`. Any C++ header that
includes the standard library fails the same way, and two tests of `dz_lsp` with it,
`completion_after_a_path_walks_every_segment_written_before_it` and
`hover_on_a_left_out_member_says_why`.

Visual Studio installs a libclang its headers accept, in `VC/Tools/Llvm/x64/bin`. T-0768 made
a project with a C++ library build with that clang; the importer still loads the first libclang
it finds.

Done when the fixture checks on such a machine with nothing set, and a libclang the user names
is still used.

## Where the code is

| What | Where |
|---|---|
| finding and loading libclang | `crates/dz_cppimport/src/clang.rs`, below `loading libclang` |
| finding Visual Studio's clang | `crates/dz/src/toolchain.rs` |

## Done (2026-12-23)

`import` (`crates/dz_cppimport/src/clang.rs`) reads with the libclang it finds first, as before. When
`yvals_core.h` refuses that one with `STL1000`, the error names the header, and the Visual Studio it
is in is the one whose `VC/Tools/Llvm/x64/bin/libclang.dll` is loaded instead, for the rest of the
process (`visual_studio_clang`). Nothing is looked for where the headers read. A libclang named in
`LIBCLANG_PATH` is never replaced, and without the "C++ Clang tools" component the refusal stands.

**Not seen on a real Visual Studio 18 with those tools**: the machine this was fixed on has headers
that want Clang 19 and an LLVM 21, so `tests/run/cppinterop` checks there either way. The test,
`crates/dz_cppimport/tests/visual_studio.rs`, makes a Visual Studio whose header refuses the first
libclang and has a second.
