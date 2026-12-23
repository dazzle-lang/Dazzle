---
id: T-0774
title: A C++ header is read with a libclang older than Visual Studio's headers accept
milestone: M7b
status: open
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
