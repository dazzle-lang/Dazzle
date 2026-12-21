---
id: T-0083
title: Build static-lib and shared-lib outputs
milestone: none
status: done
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
| The manifest: `output`, `init`, `shutdown` | `crates/dz_project/src/lib.rs`, `OutputKind`, `library_setup`, `build_output`, `Module::setup_names` |
| Names C can use | `crates/dz_project/src/cname.rs` |
| Where `#[export]` goes | `crates/dz_resolve/src/walk.rs`, `export_marker` |
| Which signatures cross, and what they reach | `crates/dz_check/src/export.rs`, `check_export`, `crossing` |
| The wrappers, the init, the shutdown and the header | `crates/dz_c/src/header.rs`; `dz_library_start` and `dz_library_stop` in `runtime.rs` |
| No owner arena in a struct that crosses | `crates/dz_c/src/lib.rs`, `arena_fields` |
| Archiving and linking | `crates/dz/src/library.rs`, called by `build` in `crates/dz/src/cbuild.rs` |
| Tests | `crates/dz/tests/library.rs` on `tests/library`; `tests/errors/library_export_*.dz` |

**Decided 2026-12-06 (the user):** only **`#[export]`** functions are a library's C surface. A library's `main` is its setup: the build generates an init function that makes the statics and then runs `main` (`MyLib_Init() { statics(); main() }`), and a shutdown that drops them. Both names are set in the manifest (a key such as `[build] init = "MyLib_Init"`, `shutdown = "MyLib_Shutdown"`), defaulting to names made from the module's. A library with no `main` still gets both. In a checking build, an exported function called before the init panics.

**Decided 2026-12-12 (the user, T-0602):** a struct that crosses the C surface holds no owner-arena pointer: its elements go on the heap, as a struct with a base's do (`arena_fields`, `crates/dz_c/src/lib.rs`), so C sees the fields it declares and the table pointer of §7.3 at most. Before `#[export]` nothing the compiler can see crosses: a Dazzle struct reaches C only through a C struct written by hand to mirror it, and one with an arena field holds a `List`, which no C header writes. Build it with the surface: the structs an `#[export]` function takes or returns, by value or through a pointer, and what they hold.

## Done (2026-12-21)

Both outputs build, spec §15.5 (r304): the library, its header, the init and the shutdown, on
gcc 13, clang 21 and MSVC on Windows. Linux and macOS are CI's to confirm: they were not run
here. `docs/log/tooling.md` says how it is built.

**Chosen while building, for the user to confirm or change.** Each refuses rather than accepts,
so it can be relaxed without breaking a program, unless it says otherwise.

1. `#[export]` in a program is an error (`DZ0315`), and only the root library's exports are its C
   surface; a dependency's are not re-exported.
2. The exported name is the function's own, with no way to give another. An exported function
   need not be `pub`.
3. Refused in a signature: `&str` and slices, arrays by value, optionals but those of a pointer,
   tuples, unions, generic instances, view structs, trait objects, closures, `own ^T`, `std`'s
   owning types by value or by pointer, generic and `!->` functions, and **an imported C
   library's types**, which want the header to include that library's.
4. The default names are `<module>_init` and `<module>_shutdown`, `::` as `_`. `init` or
   `shutdown` on a program is an error in the manifest.
5. The check that the init has run is in every debug build, and in an optimised one with
   `DZ_CHECK_MEMORY`. An init called twice, a shutdown before the init or twice, and an init
   after the shutdown panic in every build.
6. The header writes out every field of a struct that crosses, private ones too, since C needs its
   size to hold one. A struct C may only point at (an opaque one) has no spelling yet.
7. An exported function that touches a plain static is `#[main_thread]` and names its static
   kills, as any function; nothing tells C which functions those are (T-0162 asks whether
   `#[export]` should imply an entry point).
8. A library installs no signal handlers, and a panic in one ends the process.
9. Not supported: a library for the web, `--profile` or `[build] files` with one, TCC building one,
   two Dazzle static libraries in one program (each has the runtime's symbols), and unloading a
   shared one.
