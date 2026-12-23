---
id: T-0983
title: MinGW's GCC passes a value aligned past 16 bytes off its alignment
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

Found with T-0967's test. On Windows, MinGW's GCC (14.2) copies a struct passed by value to a slot
of the caller's frame that is aligned to 16 and no further, so a function given a `Wide64` whole sees
it at a wrong address about half the time, as the stack happens to fall. It does the same to plain C,
at `-O0` at least: its assembly for `whole((W){ .n = 7 }, 7)` passes `leaq -96(%rbp)` with `%rbp`
aligned to 16. Locals are right, clang and `cl.exe` are right, and the value itself is right; only code
that counts on the address, AVX's aligned moves among it, sees it.

`dz` already prefers another compiler where it chooses one for such a program. What is left is a
program built with MinGW's GCC by name, or where there is no other. Two ways: pass such a type by
pointer between the functions Dazzle itself writes, with the callee copying it to a local; or say so in
a note, as is said of TCC.

## Done (2026-12-23)

Reproduced in C with GCC 14.2 at `-O0` and `-O2`, where the address is read back through a `volatile`
pointer: without one GCC answers 0 from the type, and the program looks right.

**`dz` did not always choose another compiler.** Only a program the bundled TCC had given up did. One it
never builds, `--release` and `--shipping`, took the first of `cc`, `clang` and `gcc`, which is MinGW's `cc`
on a machine with MSYS2, and said nothing. `system_c_compiler` now passes over MinGW's where an imported
header has a type aligned past 16, as it did for C++ and CMake. Only where Microsoft's headers are
installed: elsewhere a clang that is not MinGW's has nothing to link with. So a TCC program on such a
machine is now handed to MinGW's GCC, which gets the locals right, and no longer to that clang.

**Where GCC is asked for by name, or is the only one**, it builds the program and a note says which type and
why, as T-0967 has it for TCC. It is the second of the two ways above. The first, a pointer between Dazzle's
functions, would change how every such function is called on every compiler for one compiler's bug
([GCC 54412](https://gcc.gnu.org/bugzilla/show_bug.cgi?id=54412)), and could not mend a C library's own
functions that take one by value. The note is about the type, not about whether it is ever passed whole.

`mingw_gives_way_for_a_value_aligned_past_16` in `crates/dz/tests/run.rs`, where MinGW's GCC and Visual
Studio both are.

## Where the code is

| What | Where |
|---|---|
| the types aligned past 16 | `crates/dz/src/dlls.rs`, `over_aligned` |
| the choice of compiler | `crates/dz/src/cbuild.rs`, `system_c_compiler` and `not_mingw` |
| the note | `crates/dz/src/cbuild.rs`, `build`, where `over_aligned` is asked |
