---
id: T-0657
title: gdb pretty-printers for Dazzle's types
milestone: M9
status: done
kind: feature
area: editor
---

One piece of T-0074: what gdb shows. In C every instance of a generic is a struct of its own,
named by mangling (`std_List_1_i32`, `opt_u32`, `sl_u8`), so gdb showed a `List` as its
`m_data` pointer and `m_len`, a `String` as two words of `m_store` and an allocator, and an
optional as `has` and `value`.

## Done (2026-12-14)

`editors/vscode/dazzle_gdb.py` matches the C names by regular expression, so one script covers
every program: a `String` and a `&str` print as their text, a `List` and a slice as their
elements, an optional as its value or `none`. `String` is read as `std/text/string.dz` lays it
out on a 64-bit target: the third word's top bit says the text is long, its length below that
and the text at the first word; a short text is inside the first two words, its length in
the third word's top byte. The extension sources the script in its gdb launch's
`setupCommands`. lldb, per-program natvis and the temporaries stay in T-0074.

`crates/dz/tests/gdb_printers.rs` builds a program with each, breaks in gdb after they are
made, and holds what gdb prints to their values; it is skipped where there is no gdb, so a
change to `String`'s layout is caught on a machine that has one.

| What | Where |
|---|---|
| The printers | `editors/vscode/dazzle_gdb.py` |
| Loaded when debugging with gdb | `editors/vscode/extension.js`: `nativeConfiguration`, case `gdb` |
| `String`'s layout | `crates/dz_project/src/std/text/string.dz` |
| The test | `crates/dz/tests/gdb_printers.rs` |
