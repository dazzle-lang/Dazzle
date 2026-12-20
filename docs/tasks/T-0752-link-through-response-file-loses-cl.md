---
id: T-0752
title: A link through a response file loses cl's /link
milestone: M7b
status: done
kind: bug
area: interop
---

Found on `dazzle-lang/imgui-sdl2`'s first CI run (50571593114, T-0742): `dz build
examples/opengl3` failed on the msvc row, "LNK1104: cannot open file 'SDL2-static.lib'",
after "cl : Command line warning D9002 : ignoring unknown option
'/LIBPATH:…/build/cmake/sdl2/Debug/install/lib'". T-0748 had put a long link's arguments
in one response file, one to a line, `/link` among them. In `cl.exe`'s response file,
`/link` covered only its own line, so the `/LIBPATH:` of SDL 2, built by CMake, went back
to `cl.exe`, which ignored it. The imgui binding's link went through a response file too,
but it names no library directory, so it linked.

Now `cl.exe`'s `/link` stays on the command line: the compiler's arguments go in
`link.rsp`, and the linker's in `link.linker.rsp`, which `cl.exe` hands `link.exe`:
`cl @link.rsp /link @link.linker.rsp`. GCC's and Clang's links are as they were. Pinned by
`toolchain::tests::cl_s_link_arguments_go_in_a_response_file_of_their_own`. Not yet seen
on Windows itself: imgui-sdl2's msvc row, rerun on this commit, is the check.

## Where the code is

| What | Where |
|---|---|
| the response file, and the split at `/link` | `crates/dz/src/toolchain.rs`, `fit_line` |
| where the link calls it | `crates/dz/src/cbuild.rs`, `link_with` |
