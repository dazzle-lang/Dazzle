---
id: T-1520
title: What a program prints last comes after a C++ library's, through TCC on Windows
milestone: M12
status: done
kind: bug
area: backend
filed: 2026-12-28
---

**What was wrong.** On Windows, a debug build of a program with a C++ library is made by the TCC shipped with `dz`, the
library a DLL of the system's compiler (T-0779). The two have a C library each, and each holds what was printed until it is
written. What the program printed after its last flush, a static's `drop` as it ends, was written only as `msvcrt.dll` was
unloaded, after the last lines of the library's own statics, which came later. Seen where the output is a file or a pipe.
CI's Windows row found it with T-1513's program, `cpp_statics_at_the_end`, whose lines were in the wrong order in 3 runs of 3.

**What was done.** The C that `dz` adds to such a program flushes what is held as the last thing `exit` runs: it registers
that before `main` registers anything. In the right order in 3 runs of 3, and where `main` returns.

What the two print in turn while the program runs is each held by its own C library still, as it was: a library that does not
flush what it prints may be read out of order in a file.

## Where the code is

| What | Where |
|---|---|
| The C added to a program TCC builds with DLLs | `GLUE`, `crates/dz/src/dlls.rs` |
| The test, where a TCC is beside `dz` | `the_bundled_tcc_builds_every_c_program`, `crates/dz/tests/run/compilers.rs` |
