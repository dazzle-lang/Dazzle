---
id: T-0748
title: A link of many C++ wrapper objects is too long a command line on Windows
milestone: M7b
status: done
kind: bug
area: interop
---

Found on Dear ImGui's binding's first CI run (T-0741): `dz test` failed on both Windows
rows, "cannot run `cl.exe`: The filename or extension is too long. (os error 206)", and
the same for `clang++`. The test program calls hundreds of ImGui's functions, each through a
wrapper compiled to an object of its own in the shared cache (T-0352), and the link named
every one by its full path on one command line, past the 32,767 units Windows allows.

The link's arguments are now written to a response file, `build/c/link.rsp`, and the
compiler is handed `@build/c/link.rsp`, once the line passes 30,000 characters, on every
system: GCC, Clang, `cl.exe` and emcc all read one. Each family's quoting is its own: GCC's
and Clang's backslash escapes a backslash or a quote anywhere, `cl.exe`'s only a run of them
before a quote. Not yet seen on Windows itself: the imgui binding's CI is the check.

## Where the code is

| What | Where |
|---|---|
| the response file | `crates/dz/src/toolchain.rs` `fit_line`, `response_file`, `LONGEST_LINE` |
| both links, GNU's and MSVC's | `crates/dz/src/cbuild.rs` `link_with` |
| the tests | `crates/dz/src/toolchain.rs` `a_response_file_holds_each_argument_as_its_compiler_reads_it`, `a_line_too_long_for_windows_goes_in_a_response_file` |
