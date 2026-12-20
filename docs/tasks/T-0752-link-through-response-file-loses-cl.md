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
in one response file, one to a line, `/link` among them. Microsoft's "CL command files"
says why that fails: "if the /link option appears in the command file, all options on the
rest of the line are passed to the linker. Options in later lines in the command file …
are still accepted as compiler options." So SDL 2's `/LIBPATH:`, built by CMake, went back
to `cl.exe`, which ignored it. The imgui binding's link went through a response file too,
but it names no library directory, so it linked.

The first fix (`f5dba4ae`) gave the linker a response file of its own, `cl @link.rsp /link
@link.linker.rsp`, and failed on the same row's rerun: "LNK1181: cannot open input file
'@.\build\c\test\link.linker.rsp'". `cl.exe` hands `link.exe` its arguments in a response
file of its own, and "a response file cannot embed another response file".

Now there is one response file again, and in `cl.exe`'s what follows `/link` is split: the
files, the objects and `.lib`s, which `cl.exe` hands the linker wherever they stand, are
one to a line before it, and `/link` and the linker's options, which are few (`/DEBUG`,
`/LTCG`, `/LIBPATH:`), share the last line. GCC's and Clang's are as they were. Pinned by
`toolchain::tests::cl_s_link_options_share_link_s_line`. imgui-sdl2's msvc row, rerun on
this commit, is the check on Windows itself.

## Where the code is

| What | Where |
|---|---|
| the response file, and the split at `/link` | `crates/dz/src/toolchain.rs`, `response_file` |
| where the link calls it | `crates/dz/src/cbuild.rs`, `link_with`, through `fit_line` |
