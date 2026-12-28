---
id: T-1451
title: With no Visual Studio, windows.h and intrin.h cannot be imported
milestone: M12
status: done
kind: bug
area: tool
filed: 2026-12-27
---

Importing `windows.h`, `winnt.h`, `intrin.h`, `winsock2.h`, `d3d11.h`, `shellapi.h` or `commdlg.h` on a Windows machine with no Visual Studio is refused (DZ0702): MinGW-w64's headers put `__extension__` after `extern __inline__`, in the
intrinsics that `winnt.h` includes, and libclang, which reads them as C++, stops with `_mingw_mac.h:164:31: error: expected unqualified-id`. 0.5.0 does the same. Libraries that keep `windows.h` out of their own headers, as raylib and SDL do, are not affected.

**Done 2026-12-28.** Three things stood in the way, each in how `arguments` points libclang at the bundled TCC's headers:

- `__extension__` after `extern __inline__`: defined as nothing, for nothing reads it there.
- `dz_tcc_intrin.h`, which gives TCC the intrinsics that `winnt.h` names, defines what Clang has built in: its guard is defined, so it is empty.
- TCC's `stddef.h`, found before Clang's own, makes `wchar_t` a typedef, which is no C++: TCC's folders are searched after Clang's (`-idirafter`).

`windows.h`, `intrin.h`, `winsock2.h`, `d3d11.h`, `dxgi.h`, `mmsystem.h`, `psapi.h` and `tlhelp32.h` are read, and `shellapi.h`, `commdlg.h` and `winnt.h` after `windows.h`, which they need with Microsoft's headers too. The release's smoke test on a Windows with
no compiler imports `windows.h`.

## Where the code is

| What | Where |
|---|---|
| the arguments for those headers | `crates/dz_cppimport/src/clang.rs`: `arguments` |
