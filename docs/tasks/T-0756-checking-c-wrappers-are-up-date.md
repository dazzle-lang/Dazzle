---
id: T-0756
title: Checking C++ wrappers are up to date looks up every header once per wrapper, 40 s a build on Windows
milestone: M15
status: open
kind: bug
area: tooling
---

Found on a game over the sdl2, imgui, imgui-sdl2 and imgui-opengl3 bindings (T-0740 to
T-0742), on Windows 10 with clang 22: every build that changes anything takes about 45 s,
whatever the edit, a string in one function's body included. A build with nothing changed
is 0.3 s (T-0192). `dz build --timings` after a one-line edit, with every wrapper object
already compiled:

| Phase | Time |
|---|---|
| manifests to emit C, every phase of Dazzle's own | 1.5 s |
| CMake builds, C compiler, link, build stamp | 5.0 s |
| **C libraries** | **38.8 s** |
| total | 45.1 s |

`DZ_INCREMENTAL=0` gives the same 44 s, so it is not the module reuse (T-0291). Nothing is
compiled in those 38.8 s, no `wrapping` line is printed, and `dz` runs on one core at 100%
with no child process.

**What is wrong.** The four libraries' imports make 2,858 wrapper units (`dz_c::wrapper_units`,
T-0352), each an object of its own in the shared cache with a stamp of its own, and
`wrap::build` calls `native::up_to_date` on every one, every build. Each stamp lists the
~229 files its unit's depfile named, the same headers for nearly all of them: `imgui.h`,
SDL's, and the MSVC and Windows SDK headers beneath them. 929 files are named across all
four libraries' stamps. So a build reads 2,858 stamps and makes about 655,000
`std::fs::metadata` calls on those 929 files, one at a time. A `stat` costs about 72 µs on
that machine (NTFS, with the system's antivirus), measured over the same paths: 655,000
of them are about 47 s; each of the 929 files once is 0.15 s.

T-0186 made the check trust a settled size and time instead of hashing, and said then that
"a file read once per build would do too, since the same header appears in many stamps".
With one stamp per object on T-0012's 100 modules that was enough; with one stamp per C++
declaration, the lookups themselves are the cost, and they are slowest where C++ libraries
are most used, on Windows.

**What it would take.** Look each input up once per build: a map from path to its size and
time (and hash, where one was needed) that `inputs_hold` reads through, kept for the whole
of `wrap::build` (or for the process, since the native libraries' and `std`'s objects name
many of the same system headers). The stamps can stay as they are. Checking the units in
parallel, as `run` compiles them, would divide what is left by the cores; reading 2,858
stamp files is the next cost after the lookups. Done, the edit above should be about 6 s,
nearly all of it the C compiler, the link and the build stamp, which is worth measuring next
(0.8 s for the build stamp alone).

**Also seen, separately.** The wrappers' folder is keyed by the compiler, its flags and the
module (`wrap.rs`, `key`), and the flags carry the include folders as `ws.cpp_flags` spells
them. `dz build` in the project and `dz build C:\…\project`, which the VS Code extension's F5
runs (`buildForDebugging` in `editors/vscode/extension.js`), wrapped all 2,858 units again,
about 9 minutes, though the other spelling had just compiled them; most likely the include
folders are spelt from the path as given. One spelling is cached after its first build, so it
costs once per spelling, but a key that canonicalises the folders would not pay it at all.
Worth confirming, and a task of its own if so.

## Where the code is

| What | Where |
|---|---|
| the loop over every wrapper unit, and the cache key | `crates/dz/src/wrap.rs` `build` |
| the check each unit makes | `crates/dz/src/native.rs` `up_to_date`, `inputs_hold`, `stamp_inputs`, `refreshed` |
| the stamp a compile writes | `crates/dz/src/native.rs` `write_stamp` |
| the include folders in the key | `crates/dz_project/src/lib.rs` `Workspace::cpp_flags` |
| the phase that times it | `crates/dz/src/cbuild.rs`, "C libraries" in `--timings` |
