---
id: T-0983
title: MinGW's GCC passes a value aligned past 16 bytes off its alignment
milestone: M22
status: open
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

## Where the code is

| What | Where |
|---|---|
| the types aligned past 16 | `crates/dz/src/dlls.rs`, `over_aligned` |
| the choice of compiler | `crates/dz/src/cbuild.rs`, `not_mingw` and where `over_aligned` is asked |
