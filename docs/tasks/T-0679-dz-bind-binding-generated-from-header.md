---
id: T-0679
title: dz bind: a binding generated from a header, with what needs review set apart
milestone: M7b
status: done
kind: feature
area: interop
---

Build D-0173: `dz bind` writes a binding module from a C library's header, with a Dazzle
function for each of the header's. What its types show is safe is a plain call. The rest is
set apart under `#[review("…")]`, which is an error where it is called and a warning list
when the binding itself is checked. The user's plan, 2026-12-15: build it on raylib until the
binding is very good, then try other libraries (SDL3, Box2D, miniaudio, ImGui, all in
`examples/`).

## The parts

1. **The marker.** `#[review("…")]` on a function: a call to it is an error with the text;
   checking the module that declares it warns once per function, with the text. A new
   attribute, so a §21 row and a §15.2 paragraph with its first use.
2. **The generator.** `dz bind`, reading what the importer reads (`dz_cppimport`), writes
   the binding as a module: its `dazzle.toml` with the library's recipe, which moves there
   from the program's, and its source, plain calls first, then the set-apart functions
   grouped by the type they touch.
3. **The type rule** (D-0173 point 2): which parameters and results count as plain values.
4. **The grouping and the suggestions** (point 3), by the types the set-apart functions
   share, and by names only as hints.
5. **Regeneration** (point 6): what a person wrote is kept, what is new is added, what
   changed is marked.
6. **raylib's binding**, generated, reviewed, and used by `examples/raylib`, then breakout
   and the roguelike, which call raylib directly today.

## Done means

- `dz bind` on raylib writes a binding that builds, whose safe part needs no hand edit.
- Every function D-0173 sets apart is under the marker, with a text a reviewer can act on.
- The examples that use raylib build and run through the reviewed binding, with the library
  reachable only through it.
- Tests: the type rule, function by function, on a small header; the marker's error at a
  call and its warnings in the binding; regeneration keeping a reviewed function.

## Done

Parts 1 to 4, and the start of 5: the rest is split off, part 5 to T-0682, part 6 to T-0681,
and the other libraries to T-0683, so this task is what is built.

- **The marker**, `#[review("…")]` on a function at module level (§12.8, r287). A use from
  another module is `DZ0327`, at the use, with the text; checking the declaring module warns
  `DZ0328` once per function, at its name, so the warnings are the list. A dependent is told
  nothing of a function it does not call. A body under the marker is a placeholder, so its
  unused parameters are not reported. No text is `DZ0315`.
- **The generator**, `dz bind <key> [--path] [--out]`, writes `bindings/<key>/dazzle.toml`
  (the recipe moved in, a `root` added that leads back to a library on disk, the library as
  the private dependency `native` with an `export` list) and `src/<key>.dz`, formatted.
- **The type rule**: numbers, `bool`, enums, structs of those with no array field (a C array
  field is no value, DZ0707), and text, `&cstr`, unless the recipe's `keeps` names the
  function, which takes a `const &cstr`, or the recipe has no `keeps` at all. A struct of
  numbers is the binding's own, with `_to_c` and `_from_c` conversions; a constant of one
  is written with the value the header's macro gives (`{ 245, 245, 245, 255 }`). The rest
  is set apart, its call commented out, with a text per parameter and result.
- **Grouping and hints**: set-apart functions grouped by the first type they touch; hints
  from the names only, a freeing verb as the type's `drop`, a pointer followed by a count as
  a slice, a `^mut` number as `&mut`.
- A plain call to a library that is not `thread_safe` is `#[main_thread]`. A pointer result
  says `in` its view inputs, as wide as they are, for the review to narrow. A callback is
  written by the header's name for its type.
- **Not written over**: a second run where the binding's `src/` is refuses.
- **raylib**: 598 functions, 287 plain, 311 under review, 16 own structs; the draft checks
  with exactly 311 warnings. `examples/raylib`'s program, moved onto it in a scratch copy,
  built warning-clean on clang and gcc and ran (the window, the text, the circle following
  the mouse).
- Found on the way: a `va_list` parameter's type, `^mut __va_list_tag`, was written
  `struct __va_list_tag` in C, which declares a new tag under GCC (a warning, invariant 7).
  It is now written through `va_list`.
- Tests: `a_binding_is_generated_from_a_header` (`crates/dz/tests/run.rs`) on a small
  header, each rule, the check's warnings, a program that runs on the binding with no C
  warning, `DZ0327` at a call, and the refusal to overwrite; `opened` and `opened_errors`
  (`crates/dz_driver/tests/opened.rs`): a dependency's marked function is no warning to a
  dependent, and a call to it is the one error in its file.

Not the user's decision, so said here: `dz bind` spells a C function the way Dazzle spells
one, `DrawText` as `draw_text` (T-0681 says so before the examples move).

## Where the code is

| What | Where |
|---|---|
| reading a header into declarations | `crates/dz_cppimport/` |
| the imported module Dazzle code sees, `import` | spec §15.1, "What Dazzle code sees" |
| the recipe and what it vouches for (`keeps`, `spans`, `owns`, `frees`) | spec §15.1; `crates/dz_project/` |
| the CLI | `crates/dz/src/` |
| the pattern a binding follows | spec §15.2, "A binding for a library with handles" |
| raylib's recipe | `examples/raylib/dazzle.toml` |
| the generator | `crates/dz/src/bind.rs` |
| the marker: its check, its warning, a call refused | `crates/dz_resolve/src/walk.rs` (`review_marker`, `awaiting_review`, `check_review`); `Resolution::reviews`, `crates/dz_resolve/src/lib.rs` |
| unused parameters not reported under the marker | `crates/dz_flow/src/lib.rs`, the `placeholder` test |
| `va_list`'s type in C | `crates/dz_c/src/types.rs`, `foreign_c_name` |
