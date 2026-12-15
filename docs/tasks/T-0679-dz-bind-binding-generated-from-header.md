---
id: T-0679
title: dz bind: a binding generated from a header, with what needs review set apart
milestone: M7b
status: open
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

## Where the code is

| What | Where |
|---|---|
| reading a header into declarations | `crates/dz_cppimport/` |
| the imported module Dazzle code sees, `import` | spec §15.1, "What Dazzle code sees" |
| the recipe and what it vouches for (`keeps`, `spans`, `owns`, `frees`) | spec §15.1; `crates/dz_project/` |
| the CLI | `crates/dz/src/` |
| the pattern a binding follows | spec §15.2, "A binding for a library with handles" |
| raylib's recipe | `examples/raylib/dazzle.toml` |
