---
id: T-1647
title: A C variable named as a struct is stops a build with DLLs
milestone: none
status: open
kind: bug
area: interop
filed: 2027-01-01
---

`dz dev tests/run/c_renamed` does not build on Windows, and `dz run` of it does:

    error: lib/tcc/tcc.exe failed on m_0nc_renamed.c:
    src/main.dz:25: error: struct/union/enum name expected

Its header has `struct conf` and a variable `conf`, which C keeps apart. A library's variable that is in a DLL is reached through the pointer the
system fills in, by `#define conf (*__imp_conf)`, and that also replaces the `conf` of `struct conf`, or of a field. Every library is in a DLL under
`dz dev` on Windows, and so is one that the bundled TCC cannot compile. `tools/fuzz_incremental.py --hot --seed 502` found it.

The C that Dazzle writes could name such a variable by a macro of its own, `DZ_VAR(conf)`, so that nothing else of that name is touched. A header
of the library's that reads the variable in an inline function is already read by then.

## Where the code is

| What | Where |
|---|---|
| the header with the `#define`s | `crates/dz/src/dlls.rs`: `write_header` |
| a program whose header has both names | `tests/run/c_renamed` |
