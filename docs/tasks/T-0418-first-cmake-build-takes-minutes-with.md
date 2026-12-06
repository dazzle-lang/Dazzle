---
id: T-0418
title: No command only fetches and builds the dependencies, to start in the background
milestone: M7b
status: done
done: 2026-12-06
kind: feature
area: tooling
---

**Low priority.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 12 of its report.

**What it is.** `dz check` builds a CMake recipe before it can read its headers (D-0090:
a check reads the headers a build would). SDL2's first build takes minutes. `dz` prints
"building sdl2 with CMake (Debug)" and nothing more, so a command meant to be quick looks
hung.

**What it would take.** Compiler work only. On a first build of a tree, add that it can take
minutes and happens once; perhaps CMake's progress on a terminal. And a command that only
fetches sources and builds the libraries (`dz fetch`, or `dz build --deps`), so an agent can
start it in the background and go on. Whether that is worth a command is a small choice.

**Narrowed (2026-12-06).** The warning is done: a tree with no CMake cache yet says "the
first build of a library can take minutes; later ones reuse it" beside "building sdl2 with
CMake (Debug)" (`build_cmake_libraries`). CMake's own progress is not shown: its output is
kept for the error it may hold, and a line a step is enough to say it is not hung. **What is
left needs the user's call:** whether there is a command that only fetches sources and
builds the libraries, and its spelling (`dz fetch`, `dz build --deps`, or none, since `dz
check` already does it and an agent can start that in the background). It is a new command
or flag, so not chosen here.

**Done (2026-12-06): `dz fetch`, the user's call.** Asked whether `dz check` should stop
building libraries, the user chose to keep it building what is missing, since a check reads
the headers a build installs (D-0090), and to add `dz fetch` for people as much as agents:
the command that fetches every git source at its locked commit and builds every C and C++
library, CMake and source recipes both, by the compilers and flags the build would use, and
nothing else. A check or build that follows finds it all up to date. It takes the build's
options (`--release`, `--cc`, `--cxx`), so it prepares the build that mode makes. The
first-build note now ends "and `dz fetch` does this up front", except under `dz fetch`.

Building it found an older bug: a first `dz check .` (or `build .`) in a project with no
`build/` folder wrote a CMake stamp whose location was relative, since `cmake::location`
walked up to an empty path and gave up; once the folder existed the location was canonical,
so the stamp never matched and every later command rebuilt the library, or, under `fetch`,
reported it not built (`DZ0709`). An empty parent is now `.`.

## Where the code is

| What | Where |
|---|---|
| The message, and `FETCHING`, which drops its pointer to `dz fetch` under `dz fetch` | `build_cmake_libraries`, `crates/dz/src/native.rs` |
| `dz fetch` | `cmd_fetch`, `crates/dz/src/main.rs`; the source recipes by `build_libraries_for` and the flags by `optimisation_flags`, `crates/dz/src/cbuild.rs` |
| Where a CMake build lives, for its stamp | `location`, `crates/dz_project/src/cmake.rs` |
| Test | `dz_fetch_builds_the_libraries_a_check_and_a_build_then_reuse`, `crates/dz/tests/run.rs` |
