---
id: T-0772
title: With --cc cl, CMake finds no rc.exe where the newest Windows SDK has no tools
milestone: M7b
status: done
kind: bug
area: interop
---

Found 2026-12-21 by CI's `windows` row on `070de3d7`, whose new test builds a CMake library
with `--cc cl` (T-0755). CMake could not link its first test program:

```
RC Pass 1: command "rc /fo ..." failed: no such file or directory
```

With `cl.exe`, CMake links through the Windows SDK's `rc.exe` and `mt.exe`, and finds them on
the path. Outside a Developer Prompt the path is the one `find-msvc-tools` makes, which names
the tools of the newest SDK whose libraries are installed, and nothing says that folder has
them: `rc` was not on the path the runner's was given.

## Where the code is

| What | Where |
|---|---|
| CMake's environment | `crates/dz/src/toolchain.rs`, `cmake_command`, `sdk_tools` |

## Done (2026-12-21)

Where no folder on that path has `rc.exe`, `dz` adds the newest SDK's that does. Tested with
made-up SDK folders; the machine it was written on has `rc.exe` where it is looked for, so the
CI row is what shows the whole of it: `a_header_set_up_for_another_compiler_says_which`.
