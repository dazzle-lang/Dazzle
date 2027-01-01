---
id: T-1647
title: A C variable named as a struct is stops a build with DLLs
milestone: none
status: done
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

**Done.** Dazzle's C says `DZ_VAR(conf)`, and nothing else of that name is replaced: a struct's, a field's, a local's of the program.
A field of the program's with a variable's name failed the same way, in `dz run` too where the bundled TCC builds a program whose library is C++; with a
system compiler there the program was built whole by that one, and with none it was not built.

The name alone is still replaced where a macro of the library's may say it, `#define glClear glad_glClear`, since the program's C writes the macro. A
program with a field named as such a variable is not built that way.

## Where the code is

| What | Where |
|---|---|
| the header with the `#define`s | `crates/dz/src/dlls.rs`: `write_header` |
| which variables a macro may say | `crates/dz_cppimport/src/clang.rs`: `type_macros`; `Header::macro_variables` |
| where the name is written | `crates/dz_c/src/wrap.rs`: `foreign_static`; `crates/dz_clif/src/foreign.rs` |
| programs with both names | `tests/run/c_renamed` (by `dz dev`), `tests/run/c_variable_names` |
