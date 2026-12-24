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

## The plan (2026-12-24)

Written before the backend, and kept true as the stages land. It is reached by `--backend
cranelift` alone until it builds what the C backend builds.

| Stage | Task | What it gives |
|---|---|---|
| 1 | [T-1060](T-1060-cranelift-vertical-slice-whole-program-windows.md) | A whole program with no C library, on Windows x64: from `dz` to an executable, no compiler run on it |
| 2 | [T-1061](T-1061-cranelift-calls-into-c-libraries.md) | Calls into C libraries: imported headers, struct by value, `...`, callbacks |
| 3 | [T-1062](T-1062-cranelift-recompiles-only-what-changed.md) | An edit compiles only the functions it changed |
| 4 | [T-1063](T-1063-cranelift-debug-information.md) | Debug information: lines, then variables |
| 5 | [T-1064](T-1064-cranelift-on-linux-and-macos.md) | Linux and macOS, x86-64 and aarch64 |
| 6 | [T-1065](T-1065-cranelift-jit-hot-reload.md) | Code compiled into memory, for hot reload |
| 7 | [T-1066](T-1066-lowering-as-data-where-text.md) | The lowering as data where it is C text now |
| 8 | [T-1067](T-1067-cranelift-code-as-fast-as-tccs.md) | The rest of the speed of debug builds: thread statics, small functions inlined |

Stages 2, 3 and 4 come before anyone is told to use it; 6 waits for 2; 5 and 7 can go in
parallel with the others.

**What each question came to.**

- **What the lowering gives a second backend.** Drops are written out, temporaries named and
  types concrete. But the tree (`dz_c`'s `ir.rs`) is of C text at the leaves: a type is its C
  name, `Expr::Raw` is a string wherever a cast, a helper or a struct literal is, and the drop
  glue, the arithmetic helpers, the trait tables, the statics, the type table and `main` are
  strings from the start. The unit that is data is the **piece** (`pieces.rs`): one function,
  helper, type or table by its name. So the backend asks for pieces by name, from `main` on, and
  reads the C in each with a small strict reader ([D-0220](../decisions/D-0220-what-cranelift-backend-reads-from-the-lowering.md),
  open). Stage 7 replaces the reader a kind of node at a time. What it does not know it refuses.
- **The runtime** stays C: `dz_rt.c` as it is, compiled once by the TCC shipped with `dz` into
  an object every project shares, as the C backend's is. Porting it to Rust or Dazzle would be a
  second runtime to keep the same. What the header defines inline (checks, division, casts,
  string comparison) is read from the header and compiled with the program: a call for each
  would cost more than the check.
- **Struct by value.** Cranelift knows registers for integers and floats, not structs.
  Windows x64: 1, 2, 4 or 8 bytes as an integer, any other as a pointer to a copy; a result
  the same, its pointer first and handed back. System V (Linux and macOS x86-64): up to 16 bytes
  in two registers, each integer or float by what its eight bytes hold, larger in the stack's
  argument area. AAPCS64: up to four floats of one kind in float registers, else up to 16 bytes
  in two integer ones, larger by pointer; Apple's packs small arguments on the stack.
- **`...`.** Cranelift has no variadic call. On Windows x64 and Apple's aarch64 one can be
  declared for each call: Windows wants a float in both registers, Apple's every extra argument on the
  stack. System V wants the number of float registers in `al`, which Cranelift cannot set: a
  small C function made for each such signature, by TCC, is the way that needs nothing of it.
- **Calls into C libraries** need the header's prototypes as types (`dz_cppimport` has them),
  and a macro or `static inline` function of a header needs a C compiler: the shim the C
  backend generates for C++ (`wrap.rs`) is the shape. A library is a DLL of its own as it is with
  TCC (T-0779).
- **Debug information.** Cranelift gives each instruction a source location, and a line table
  is written from it with `gimli`; TCC's linker carries DWARF through. Where a variable is
  comes from its value labels.
- **Traps and checks.** Overflow, bounds, division, null and casts are checked in the lowering
  and call the runtime's panics, which say the line, so Cranelift's own traps are only for code
  nothing reaches. Two of its instructions trap where C's do not say anything: dividing by zero or
  `MIN / -1`, already checked, and float to integer, for which the saturating form is used.
- **Stack overflow** is found by the guard page, so a large frame must touch each page:
  Cranelift's inline stack probes.
- **Threads and `#[thread_local]`.** Cranelift's thread-local access is for COFF, ELF's general
  dynamic or Mach-O, none of which TCC's Windows linker resolves. The program's thread statics are
  one block, whose address the runtime gives, asked for once in each function that uses it.
- **Panics** abort in the runtime; there is nothing to unwind (§9.8), so nothing of
  the program needs unwinding. Windows does: it runs the handler that reports a stack overflow only once it
  has walked the stack, so each function has its entry in `.pdata` (T-1060).
- **Over-aligned types**: Cranelift aligns a frame to 16. More is room to round up in.
- **`static`** is data in the object, or made at first use by code, which is in the pieces.
  **`#[inline]`** is not done: Cranelift inlines nothing on its own (stage 8).
- **Linking with nothing installed.** The TCC shipped with `dz` links. Its objects are ELF on
  every system and it cannot read COFF, so the object is written as ELF, on Windows as well. A linker of
  the system's would need COFF, and the runtime compiled for it.

**Risks.** Two backends that must agree: every test program runs on both, and what one of them cannot
do is refused, never guessed. The reader follows what `dz_c` writes, so a new form in it stops
this backend until the reader knows it; the corpus is what finds it (`tests/run`, T-1060).
Cranelift is a large dependency (D-0221) and its versions move with the Rust compiler's.

**What it builds on.** T-0338 builds the C backend's lowering as data (drops written out,
temporaries named, every type concrete); how far that goes is above.

**Where the code is**

| What | Where |
|---|---|
| The lowering both backends share | `crates/dz_c/src/` (`pieces.rs`: `Pieces`) |
| The backend | `crates/dz_clif/src/`, listed in its `lib.rs` |
| The build and the link | `crates/dz/src/clif.rs` |
| The backend chosen per build | `crates/dz/src/main.rs` (`backend`) |
