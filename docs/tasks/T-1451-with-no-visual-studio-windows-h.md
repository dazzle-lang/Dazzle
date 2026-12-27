---
id: T-1451
title: With no Visual Studio, windows.h and intrin.h cannot be imported
milestone: M12
status: open
kind: bug
area: tool
filed: 2026-12-27
---

Importing `windows.h`, `winnt.h`, `intrin.h`, `winsock2.h`, `d3d11.h`, `shellapi.h` or `commdlg.h` on a Windows machine with no Visual Studio is refused (DZ0702): MinGW-w64's headers put `__extension__` after `extern __inline__`, in the
intrinsics that `winnt.h` includes, and libclang, which reads them as C++, stops with `_mingw_mac.h:164:31: error: expected unqualified-id`. 0.5.0 does the same. Libraries that keep `windows.h` out of their own headers, as raylib and SDL do, are not affected.

Probably enough: `-D__extension__=` where `arguments` points libclang at the bundled TCC's headers. T-1450 has how a machine with no Visual Studio is tried on one that has it.

## Where the code is

| What | Where |
|---|---|
| the arguments for those headers | `crates/dz_cppimport/src/clang.rs`: `arguments` |
