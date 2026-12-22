---
id: T-0343
title: A Cranelift backend: faster builds inside dz, and a JIT for hot reload
milestone: none
status: open
kind: feature
area: codegen
---

**What it is.** Dazzle has two backends by the user's direction (2026-12-02,
[D-0145](../decisions/D-0145-c-is-the-foreign-interface-and.md)): C, whose output any C
compiler builds (clang, GCC, MSVC or TCC), and **Cranelift**, beside it rather than instead of
it. Cranelift is wanted for:

- **compile times**: code generated inside `dz`, with no C text written and no C compiler run;
- **debug builds that run faster** than TCC's code, since Cranelift allocates registers and
  optimises a little;
- **a JIT**: code compiled into memory, which is what hot reload needs (a rebuilt module
  swapped into a running game, keeping its state).

**What D-0145 says it costs** (its "Other backends" list): passing a struct by value to C is
Dazzle's to implement, since Cranelift leaves the C calling convention for aggregates to its
user; macros and `static inline` functions in C headers still need a C compiler; its DWARF is
weaker than clang's; it targets x86-64, aarch64, riscv64 and s390x only, so C output stays for
consoles, 32-bit embedded and shipping; and it is a large Rust dependency of `dz`.

**With C and C++ libraries**, a program built by Cranelift reaches them as one built by TCC
does, each library a DLL of its own (T-0779), so it is not kept out of such projects.

**What it builds on.** T-0338 builds the C backend's lowering as data (drops written out,
temporaries named, every type concrete), so a Cranelift backend lowers from the same form
rather than from C text. Start once `dz_c` is the only backend (T-0341, T-0342).

**Where the code is**

| What | Where |
|---|---|
| The lowering both backends share | `crates/dz_c/src/` |
| The backend chosen per build | `crates/dz/src/main.rs` (`--backend`), `crates/dz/src/cbuild.rs` |
