---
id: T-1590
title: "`io`, a module inside `std`: what is typed or piped in, and bytes out"
milestone: M12
status: done
kind: feature
area: stdlib
filed: 2026-12-30
---

The first half of T-0891. `io::read_line() -> String?`, `io::read_text() !-> String`, `io::read_bytes() !-> List<u8>`, `io::write_bytes(&[]u8) !-> void`
and `io::flush()`, which was `Process::flush` (spec §14.4, r543, D-0283).

**The name** took three tries. It was a type `Input` as first built, and a program of ours stopped compiling: its game library has an `Input` too, as most have, and two opened libraries with one name are an error where it
is written (`DZ0310`). Then a type `stdin`, which holds nothing and is a type only because `std` had no modules. The user chose a module, and `io` (D-0283).

**A module inside `std`** is a folder under `std/modules`. The resolver makes the symbol of it that it makes of a C++ namespace, so the checker, completion and `dz api` knew what to do with it. New for it: a private name in it is refused, which no
C++ namespace has; a bare `read_line()` is told to write `io::read_line`; its functions have C names of their own, `std__io__…`; and a file of it names its neighbours bare.

**How it reads.** From the system itself, not by C's `fread`, which waits for a whole buffer. A Windows console is read in UTF-16, as its output is written: read as bytes it is in an old code page, and `ação` comes out wrong.
Bytes that are no UTF-8 read as U+FFFD in a line, which has no failure to give, and are an error in `read_text`. One thread reads at a time, so a line is whole. What was read ahead is kept by the runtime, so a reload of `dz dev` loses none.

**How it writes.** To the system itself too, after sending out what `print!` holds: standard output is a text stream on Windows, where C writes `\n` as two bytes. So each call is a system call, and small pieces are better gathered first.

**Tried by hand**, as no test types: on Windows, keys written into a hidden console with `WriteConsoleInputW`, `ação ✓ 日本 😀`, an empty line, and Ctrl+Z; a reload with 34 of 40 lines still in the pipe, none lost; and the web
build in Node. Not tried: what a browser's page does, where Emscripten asks with a box of its own.

## Where the code is

| What | Where |
|---|---|
| `io` | `crates/dz_project/src/std/modules/io/` |
| which file is of which module | `std_submodule` in `crates/dz_project/src/lib.rs`; `submodule`, `lookup_own`, `submodule_of` in `crates/dz_resolve/src/lib.rs` |
| its C names | `home_c` in `crates/dz_c/src/lib.rs` |
| what reads and writes | `dz_in_fill`, `dz_native_input_read`, `dz_native_output_write` in `crates/dz_c/src/runtime/files.c` |
| tests | `crates/dz/tests/run/io.rs`, `crates/dz_driver/tests/std_modules.rs` |
