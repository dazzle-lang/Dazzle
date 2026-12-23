---
id: T-0758
title: An edit's build on Windows is 6.5 s with C++ libraries, of which about 1.2 s is compiling
milestone: M15
status: open
kind: feature
area: tooling
---

Measured after T-0756, on the game that found it (the sdl2, imgui, imgui-sdl2 and
imgui-opengl3 bindings, glad, stb_image), on Windows 10 with clang 22 and lld, at
`b343c33f`: a one-line edit to a string in a function's body builds in 6.5 s at best, and
11–17 s while the editor's language server is analysing the same edit. Of the 6.5 s, the
work the edit needs is Dazzle's own phases (~0.7 s) and clang compiling the one C file that
changed, `inmost_vibes.c` (0.5 s, measured with `-ftime-report`, 0.37 s of it the front
end over SDL's, glad's and stb_image's headers). Only that file is compiled again, so the
module reuse of T-0291 and the objects' stamps do their part. The rest is `dz` checking what
cannot have changed, and starting processes:

| Phase (`--timings`) | Time | What it does on an edit |
|---|---|---|
| CMake builds | 0.68 s | runs `cmake --version` and `ninja --version`, and walks SDL's source tree (`tree_hash`, 1,759 files) to key the build |
| C and C++ headers | 0.19 s | checks the imported headers |
| Dazzle's phases, manifests to emit C | 0.7 s | the edit's own work |
| C libraries | 0.49 s | reads 2,858 wrapper stamps (T-0756 left this, the lookups gone) |
| C compiler | 1.44 s | `inmost_vibes.c`: 0.5 s of compiling, the rest starting clang |
| link | 2.2 s | lld's own work 0.47–0.9 s (`/time`), the rest starting `clang++` and `lld-link` |
| build stamp | 0.8 s | reads every linked object's stamp, opens and hashes every header the import read again and `SDL2-static.lib` (18 MB) whole, and walks SDL's source tree a second time (`tree_signature`) |

**Starting a process is most of the compile and the link.** `clang --version` took
0.9–1.5 s that day, on every start (a fresh copy of the binary too), with 30–50 ms of CPU:
the rest is waiting for the 105 MB image, and `lld-link`'s 71 MB took 1.0 s. A small
program starts in 30 ms there, and the same `clang --version` took 0.22 s earlier the same
day, so part of it is that machine's state, which Defender's real-time protection (off),
memory (10 GB free) and the disk (NVMe) do not explain. But `clang++ -###`, which runs
nothing, took 1.3 s, and the link goes through the driver, which then starts `lld-link`:
two starts of a large binary for one link, and a third for the compile. Telling the driver
where MSVC and the SDK are (`-Xmicrosoft-visualc-tools-root`, `VCToolsInstallDir`)
changed nothing.

**What it would take**, in order of what it saves here; each is worth doing alone:

1. **A CMake build from a pinned source is not walked.** A recipe with `git` and a `rev`
   or `version` builds from a checkout of one commit in the cache, which nothing rewrites:
   key it by the commit, not by `tree_hash`, and leave it out of the build stamp's `tree`
   lines. Keep the walk for a vendored source, a `cmake` folder of the project's own.
   And remember in the CMake stamp that `cmake` and `ninja` ran, by their paths, sizes and
   times, instead of running `--version` each build. Saves 0.6–1.3 s.
2. **The build stamp reuses what the build already knows.** The objects' stamps were just
   checked, through T-0756's `Lookups`; the headers the import read were just hashed by it.
   Record those rather than opening and hashing them again, and record a library such as
   `SDL2-static.lib` by size and time, as T-0186 does for headers, rather than by its
   hash. Saves ~0.7 s.
3. **One stamp per wrapper folder.** A library's units are compiled under one key, so one
   file can list every unit's inputs, or say that none changed since a time, instead of
   2,858 files read each build. Saves ~0.4 s.
4. **Link with `lld-link` directly**, by the command the driver gave the last time
   (`clang++ -###`), kept in a stamp with the driver's own path, size and time, so it is
   asked again only when the compiler or the link's inputs change kind. One start of a
   large binary fewer each link: ~1 s on that machine, less on a fast one. GCC's and
   macOS's drivers may keep theirs.
5. **A precompiled header for the program's C.** Each module's C includes the same
   imported headers; a PCH of them, built once per set of imports and flags, leaves the
   0.37 s front end mostly to the module's own code.
6. **Debug builds link the program's C and C++ libraries as DLLs** (now T-0779: one each, and
   TCC for the program). SDL, the C++
   libraries' sources and their wrappers change only when a recipe does, yet every link
   reads them: linking only the program's own objects took lld ~0.2 s against
   0.47–0.9 s (measured with `/force:unresolved`, its phases only). A development build
   could link them once into a DLL beside the program, carried as T-0716 carries files,
   and the program against its import library. Release builds stay static, for LTO. What
   stays in the program is mostly Dazzle's own C for `std` and the bindings (3.7 MB of
   objects here), which is compiled per program for its generics and cannot move. Not
   T-0083, which is a Dazzle module built as a library for C to call, though both need a
   DLL and an import library from `dz`.

With 1 to 4, an edit's build there would be about 2 s; with 5 and 6 as well, and processes
starting as they did earlier that day, about 1 s, nearly all of it Dazzle's own phases,
which are then the next thing to measure. The language server analysing the same edit at
the same time doubled the build: worth seeing whether the build and the server can share
the analysis, or the build wait for it.

## Done so far (2026-12-20)

Items 1 and 2; 3 to 6 are still to do, and the task stays open for them.

- **1. A CMake build from a pinned source is not walked.** A source inside a checkout of one
  commit in the per-user cache (`dz_project::fetch::is_pinned_checkout`), which is made once
  and never rewritten, is keyed by its path, already in the stamp's setup line, not by
  `tree_hash`; the build stamp records it as `pinned <dir>`, checked by its still being one,
  not walked by `tree_signature`. A vendored source is still walked. `cmake` and `ninja`
  found on the `PATH` are run once per file they are: `tools-ran` in the cache lists each
  that ran and worked by path, size and time. The first build after this re-runs CMake once
  in the existing tree, since the key's form changed.
- **2. The build stamp reuses what it knew.** `Input::known` takes the hash the last stamp of
  the same build recorded for a file whose size and settled time are unchanged, as T-0186's
  check trusts them, so the imported headers and `SDL2-static.lib` are not read again.
- **Measured on Windows on 2026-12-23**, on `examples/imgui` (SDL 2, ImGui and two backends; not the
  game above, and another PC): 1.65 s. Then the build stamp stopped parsing the same lists of
  headers again, and a cached import asks for each file once: 1.25 s. Item 6 was T-0779, and an
  import that was parsed again for no reason T-0923. Where it goes now:

| Phase | Time |
|---|---|
| CMake builds | 59 ms |
| C and C++ headers | 47 ms |
| Dazzle's phases, manifests to emit C | 535 ms, of it 166 emit C and 123 the type check |
| C libraries | 146 ms, half of it opening the wrappers' stamps |
| C compiler (TCC) | 104 ms |
| library DLLs and link | 93 ms |
| build stamp | 194 ms, 80 of it opening the same stamps |

- **3. One stamp per wrapper folder**, later on 2026-12-23: `checked`, in the folder, lists the
  files its wrappers read and each object by size and time, so an edit's build opens four files
  in place of some 800 (`crates/dz/src/checked.rs`). The objects' own stamps are still written as
  they compile, and asked once a header has changed. With `cl.exe` those of the wrappers a program
  calls are still read, for the compiled header to link with each. On the same example and PC, two
  runs of eight edits with each `dz`, in turns:

| | Before | After |
|---|---|---|
| the whole build | 1,262 and 1,268 ms | 1,108 and 1,111 ms |
| C libraries | 146 and 142 ms | 89 and 89 ms |
| build stamp | 180 and 184 ms | 126 and 128 ms |

Still to do: 4 and 5, which only matter with clang, as a release build or `--cc` uses.


## Where the code is

| What | Where |
|---|---|
| the CMake builds' key, the tree walk, the `--version` runs | `crates/dz/src/native.rs` `build_cmake_libraries`, `tree_hash` |
| the build stamp, its tree walk and its hashing | `crates/dz/src/fresh.rs` `try_write`, `tree_signature` |
| the wrappers' stamps and their check | `crates/dz/src/checked.rs` (a folder's); `crates/dz/src/wrap.rs` `build`; `crates/dz/src/native.rs` `Lookups`, `all_current` (an object's own) |
| the link | `crates/dz/src/cbuild.rs` `link_with`; the response file in `crates/dz/src/toolchain.rs` |
| what each phase is timed as | `crates/dz/src/cbuild.rs`, `crates/dz_driver/src/lib.rs` (`--timings`) |
| files carried beside the program | T-0716 |
