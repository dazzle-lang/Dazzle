---
id: T-1450
title: On a Windows with no Visual Studio, dz could not read stdlib.h
milestone: M12
status: done
kind: bug
area: tool
filed: 2026-12-27
---

A release's `dz` reads the C library's headers from the TCC it carries where the machine has no Visual Studio, and it could no longer build any program there: `stdlib.h` stopped with
`_mingw_mac.h:164:31: error: expected unqualified-id`. The trial run of the 0.6.0 release found it (its step with every compiler moved away); no release had it.

T-0779 wrote `_abs64`'s prototype in the bundled TCC's `stdlib.h` as `static __inline__ __extension__ __int64 ...`. TCC takes the words in any order; libclang, which reads the header as C++, wants `__extension__` first.
`tools/release.py` writes it so now. Checked with a TCC built by it, in the layout of a release, with no Visual Studio to be found: `dz new` and `dz run` work, `tests/run/cinterop` passes, and of 20 headers imported one at a time
(the C library's and the Windows API's) each reads or not as with 0.5.0's TCC. Those that do not are T-1451.

## Where the code is

| What | Where |
|---|---|
| the edits to MinGW-w64's headers | `tools/release.py`: `tcc_headers` |
| reading them | `crates/dz_cppimport/src/clang.rs`: `arguments`, `tcc_headers` |
