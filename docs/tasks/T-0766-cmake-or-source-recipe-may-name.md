---
id: T-0766
title: A CMake or source recipe may name prebuilt libraries per target, used when the toolchain matches
milestone: M7b
status: open
kind: feature
area: interop
---

The user's idea (2026-12-20): a binding could provide built libraries for common targets, so
a first build on Windows, Linux or macOS does not spend minutes compiling them. SDL 2's CMake
build is minutes on Windows (T-0418), and raylib's sources are compiled on every new machine.

This suits a **C library**: its ABI is C's, so one build per target and toolchain serves
every program over it. It does not suit the **C++ wrappers** `dz` generates, whose text
changes with `dz`, the compiler and the flags. T-0765 makes those cheap to build instead.

**What it would take.** A design for the user first, then building it.

- **In the recipe**, a table of prebuilt files per target, each a URL and its sha256:
  `[cpp.libs.sdl2.prebuilt] windows-msvc-x86_64 = { url = "…", sha256 = "…" }`, with its
  install's headers and the libraries to link, as a CMake install lays them out. The hash is
  in the recipe, which the lock pins, so a prebuilt file is as fixed as the source.
- **`dz` uses one only when everything it was built for matches**, and builds from source
  otherwise, saying which and why:
  - the target, and on Windows MSVC against MinGW and the C runtime (`/MD` or `/MT`, debug or
    release);
  - on Linux, a glibc no newer than the machine's (so it is built on an old one);
  - on macOS, the architecture and the deployment target;
  - the recipe's default `options` only: a project that sets its own builds from source.
- **Where they come from.** For SDL, its official releases (development packages for Windows,
  frameworks for macOS) may already be enough; for others, the binding's own CI built at its
  tag and attached to the release. A Linux system's package (`pkg-config`) is a third source
  worth weighing.
- **Kept in the project's `build/`**, by hash, as git checkouts will be (T-0782);
  `dz fetch` downloads them, and offline only what is there is used.
- A way to refuse them, for a build that must be from source: a manifest key or a flag.

**A shipped library is a DLL for debug builds** (T-0779), used as it is, and a static library for
a release build that wants one file. A C++ one is linked with its wrappers into one DLL, from
its static library, since `dz` generates the wrappers on the user's machine.

**Settled (2026-12-22, the user):** prebuilt libraries are how a first build becomes fast, as
Odin ships SDL's; a project that uses one needs its headers, and neither its C sources nor a
compiler for them. Until then a library is built in each project's `build/` (T-0780, dropped).
Measured the same day: SDL 2 is 182 s of a game's 344 s first build on Windows, ImGui's wrappers
150 s, which T-0765 is for.

Questions for the user: the recipe's spelling; whether a system's packages count; whether
`dz` downloads binaries by default or only when a project says so.

## Where the code is

| What | Where |
|---|---|
| a recipe's keys | `crates/dz_project/src/lib.rs` `cpp_section`; `crates/dz_project/src/cmake.rs` `CmakeBuild` |
| CMake builds and their stamps | `crates/dz/src/native.rs` `build_cmake_libraries` |
| fetching into the cache | `crates/dz_project/src/fetch.rs` |
