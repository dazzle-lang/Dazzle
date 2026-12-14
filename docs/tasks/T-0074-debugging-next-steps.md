---
id: T-0074
title: Debugging, next steps
milestone: M9
status: open
kind: feature
area: editor
---

**What it is.** Step one is done: `dz build` makes a debug build a native debugger runs,
with `#line` directives so a breakpoint and a step land on `.dz` lines, and the VS Code
extension hands it to a debugger with `editors/vscode/dazzle.natvis`. What is left is what
the debugger *shows*: a `List<i32>` as its elements, a `String` as text, an optional as
its value or "none", and no compiler temporaries among the locals.

**Since the C output (checked 2026-12-05)** most of `dazzle.natvis` describes types that no
longer exist: `dz::rt::str`, `dz::rt::Slice<*>`, `dz::rt::Array<*,*>`, `dz::rt::Opt<*>` and
`dz::rt::Range<*>` were the C++ runtime's templates. Only `dz_str` is a C type
(`crates/dz_c/src/runtime.rs`). In C every instance is a struct of its own, named by
mangling: `List<i32>` is `struct std_List_1_i32 { m_data, m_len, m_cap, m_allocator }`, an
optional `opt_…`. Natvis matches a name with `*` only in template arguments, so one entry
cannot cover every `std_List_1_*`; the C++ output's plan, a common template base in the
shim, has no C equivalent.

**What it would take.**

- **Natvis written by `dz` per program**, beside the build, one entry per instance of a
  `std` container, optional, slice and range the program has (the C output knows them all
  when it lowers). Natvis is what Visual Studio and the VS Code C/C++ debugger read on
  Windows.
- **lldb pretty-printers** for the same: lldb matches type names by regular expression
  (`type summary add -x`), so one script covers every instance, loaded by the extension
  as gdb's is. gdb's is built (T-0657, `editors/vscode/dazzle_gdb.py`); read it for how
  each type is laid out, a `String` above all.
- **Temporaries out of the locals list.** The C names its temporaries `t_N`, `recv_N`,
  `it_N` and `a_N` (thousands of them in `rogue.c`). Scoping each in a block of its own
  hides most; the rest need a naming a debugger's filter can match.
- Update or replace `editors/vscode/dazzle.natvis` with the first item (the extension's own
  `CLAUDE.md` has its rules).

Compiler and editor work only, for `docs/log/`.

## Where the code is

| Piece | Location |
|---|---|
| The natvis the extension hands the debugger | `editors/vscode/dazzle.natvis`, `editors/vscode/extension.js` |
| gdb's printers, and their test | `editors/vscode/dazzle_gdb.py`, `crates/dz/tests/gdb_printers.rs` |
| The runtime's C types (`dz_str`, …) | `crates/dz_c/src/runtime.rs` |
| How an instance's C name is made | `mangle` in `crates/dz_c/src/lib.rs` |
| The `#line` directives and temporaries | `crates/dz_c/src/lower.rs` |
