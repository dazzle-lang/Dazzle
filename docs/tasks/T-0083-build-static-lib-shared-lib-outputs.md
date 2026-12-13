---
id: T-0083
title: Build static-lib and shared-lib outputs
milestone: none
status: open
kind: feature
area: codegen
---

**What it is.** `[build] output` accepts `"executable"`, `"static-lib"` and `"shared-lib"`
(spec §3.1), and `dz_project` parses all three into `OutputKind`, but nothing past the
manifest reads it: `dz build` always builds a program. A library module with no `main` is
refused with DZ0802, *"module `lib1` has no `main`"*, whose help says to set
`output = "static-lib"`, which the module already has (checked 2026-12-05).

**Why it matters.** A C or C++ codebase adopts Dazzle one module at a time by linking a
Dazzle library and calling it. Since D-0145 the foreign interface is the C ABI, so a Dazzle
library is a C library: an archive or a shared object and a C header.

**What it would take.**

1. A static-lib module builds an archive (`.a`, or `.lib` on Windows), and a shared-lib
   module a `.so`, `.dylib` or `.dll`, into `build/`, with a C header for its public
   functions. The C build already compiles each module to objects (`crates/dz/src/cbuild.rs`)
   and `std` and the runtime to objects every project shares (`crates/dz/src/shared.rs`,
   T-0350); a library is those objects archived or linked without a `main`.
2. DZ0802 (`crates/dz_c/src/lib.rs`, where `g.no_main` is reported) is skipped when the
   output is a library, and its help stops suggesting what is already set.
3. An end-to-end test where a small C program links a Dazzle library and calls it,
   warning-clean under clang and gcc (invariant 7).
4. **A design question to settle first, with the user:** what a Dazzle library's public C
   surface is. Which declarations are exported, under what names (the C output mangles
   them), whether a generic's instances or an `!->` function can cross the boundary, and how
   a caller starts the runtime that `main` starts today. That is language design, not
   something to decide in the implementation.

Raised on 2026-10-22; rewritten for the C output on 2026-12-05.

## Where the code is

| Piece | Location |
|---|---|
| The manifest's output kind | `crates/dz_project/src/lib.rs`, `OutputKind` |
| The C build | `crates/dz/src/cbuild.rs`, `build`; the shared `std` and runtime objects in `crates/dz/src/shared.rs` |
| The missing-`main` error | `crates/dz_c/src/lib.rs`, `g.no_main` → DZ0802 |

**Decided 2026-12-06 (the user):** only **`#[export]`** functions are a library's C surface. A library's `main` is its setup: the build generates an init function that makes the statics and then runs `main` (`MyLib_Init() { statics(); main() }`), and a shutdown that drops them. Both names are set in the manifest (a key such as `[build] init = "MyLib_Init"`, `shutdown = "MyLib_Shutdown"`), defaulting to names made from the module's. A library with no `main` still gets both. In a checking build, an exported function called before the init panics.

**Decided 2026-12-12 (the user, T-0602):** a struct that crosses the C surface holds no owner-arena pointer: its elements go on the heap, as a struct with a base's do (`arena_fields`, `crates/dz_c/src/lib.rs`), so C sees the fields it declares and the table pointer of §7.3 at most. Before `#[export]` nothing the compiler can see crosses: a Dazzle struct reaches C only through a C struct written by hand to mirror it, and one with an arena field holds a `List`, which no C header writes. Build it with the surface: the structs an `#[export]` function takes or returns, by value or through a pointer, and what they hold.
