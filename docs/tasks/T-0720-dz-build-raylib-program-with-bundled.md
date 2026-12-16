---
id: T-0720
title: "dz build of a raylib program with the bundled TCC fails on Windows: no dinput.h"
milestone: M12
status: open
kind: bug
area: build
---

Found 2026-12-16 on Windows: `dz build examples/breakout` with no compiler named is a debug
build, so it takes the bundled TCC (T-0347), and raylib's GLFW fails:

```text
…/raylib-…/src/external/glfw/src/win32_platform.h:69: error: include file 'dinput.h' not found
```

TCC's Windows API headers (`lib/tcc/include/winapi`) have no `dinput.h`, and none of
DirectX's. `beyond_tcc` sends a library TCC cannot build to the system's compiler (CMake,
C++, Objective-C, frameworks), but a C library that includes a header TCC lacks gets past
it. A release user with no compiler of their own gets this error on the first build of the
game example. With `DZ_CC` set to cl, clang or gcc it builds and runs.

What to decide: whether raylib's recipe (or any recipe) can say it needs headers TCC lacks,
whether `beyond_tcc` asks TCC to preprocess the library's sources first, or whether the
bundle carries the few headers GLFW needs (MinGW-w64 has a `dinput.h`; its licence would
need checking).

## Where the code is

| What | Where |
|---|---|
| Which libraries TCC cannot build | `crates/dz/src/cbuild.rs` (`beyond_tcc`, `c_compiler`) |
| What the bundle holds | `tools/release.py` (`cmd_tcc`) |
