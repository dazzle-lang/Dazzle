---
id: T-0409
title: Two dz processes building one CMake tree: DZ0709 after a build that just ran
milestone: M7b
status: done
kind: bug
area: tooling
---

Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 11 of its report.

**What it is.** The first `dz build` printed "building sdl2 with CMake (Debug)", then
DZ0709, "`sdl2` is built with CMake and has not been built in this folder yet", instead of
the real failure. The next `dz check` built it again and reached the real error. Two `dz.exe`
processes were running at the time.

**Why it is this way (a guess).** A CMake build deletes the install folder before it
builds (`remove_dir_all(&install_dir)` and the stamp, in `build_cmake_libraries`), and
nothing stops a second `dz` (a `dz check` the agent left running, or one an editor ran)
from doing the same to the same folder. Between the two, `read_cmake_installs` finds no
stamp, `built_here` is false, and the import says the library is not built. The editor
never runs CMake (D-0090), so a second command line `dz` is the likelier other process.

**What it would take.** First, reproduce: two `dz check` on one fresh project with a CMake
recipe, started together. If that is it, a lock file per build tree
(`build/cmake/<lib>/<config>.lock`, held while configuring, building and installing; a
second process waits and then finds the stamp current), and the message for an install that
vanished mid-build. Compiler work only.

**Done (2026-12-06).** Reproduced in part on Linux: two `dz check` on one fresh copy of
`tests/run/cmake`, its configure slowed, both ran CMake in the one tree, each having removed
the tree the other was building. Both happened to succeed there; on Windows, where a file
open in one process cannot be removed by another, the same removals fail partway, which
fits the report. Now a lock file per tree, `build/cmake/<lib>/<config>.lock`, is held from
reading the stamp to the end of the install; a second `dz` says it is waiting, then finds
the stamp current and builds nothing. `std::fs::File::lock` is newer than the workspace's
`rust-version` (1.75), so the lock is a file made with `create_new`, touched every two
seconds by a thread while held, and taken over once twenty seconds stale, which is what a
`dz` killed mid-build leaves. Test `two_dz_processes_build_one_cmake_tree_once` in
`crates/dz/tests/run.rs`: the second process starts during the first's configure, and the
library is built once.

## Where the code is

| What | Where |
|---|---|
| The build | `build_cmake_libraries`, `crates/dz/src/native.rs`; the lock is `TreeLock` there |
| Reading what was installed | `read_cmake_installs`, `crates/dz_project/src/lib.rs`; `CmakeBuild::built_here`, `cmake.rs` |
| DZ0709 | `crates/dz_project/src/lib.rs`, where `!c.installed` |
