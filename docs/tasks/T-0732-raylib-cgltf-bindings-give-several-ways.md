---
id: T-0732
title: The raylib and cgltf bindings give several ways to do one thing, and models' materials cannot be changed through what reads them
milestone: M7b
status: open
kind: feature
area: interop
---

**The user's words (2026-12-16), writing a game with both bindings:** "I notice that the
API for raylib and cgltf is so bad. Like, I can load shaders in different ways, I can render
stuff in different ways... For example I can do `rl::Shader::load` or
`rl::gl_load_shader_program`. Accessing the material, I can also go through functions or
through public fields, but then doesn't allow me to change..." Nothing is to be changed yet:
this is the list of what is wrong, for when the bindings' API is redesigned. Which way each
should go is the user's call.

The program that met all of this is `C:\Users\marco\Documents\RustProjects\testdz\test_cs`:
a Blender head, read with `cgltf` 0.2.0, its shape keys blended each frame with
`Primitive::morph`, drawn by raylib 0.3.3 with a custom lit shader.

## Decided 2026-12-16 (the user)

- **No distinct types: each GL id is a type of its own, a struct.** The user asked whether
  Dazzle has distinct types, since a shader program that is a `u32` takes any number. It
  does not: T-0069 (`type Radians = distinct f32`) was dropped on 2026-12-06, "a one-field
  struct with the operator traits does what `distinct` would", and that decision stands. For
  a handle a struct does more than a distinct `u32` could: `Shader` already owns its id, so
  it is never a number made up, never used after it is unloaded, and unloaded once (§15's
  "A binding for a library with handles"). A distinct `u32` would stop only the first.
  So every id rlgl hands out gets a type the binding alone makes: a shader program, a shader
  stage, a texture, a vertex array, a vertex buffer, a framebuffer, a shader storage buffer.
  Those it frees own it, move-only with a `drop`; one it does not, the default shader's or
  texture's, is a value that cannot be unloaded.
- **The `gl_*` functions move to a submodule, `rl::gl::`, typed.** Out of `rl::`'s own
  list, so the high-level API is what a program meets first; `gl::load_shader_program`
  returns a `Shader`, the same type `Shader::load` does, so the two ways are one type and a
  `Model` takes either. Nothing low-level is lost.
- **A load that can fail is fallible.** `Shader::load`, and every other load of a file or of
  memory (textures, images, models, fonts, sounds, music, materials, animations), is
  `!-> T`, as `gltf::Asset::load` is: `rl::Shader::load(vs, fs) or { e -> … }`, its error
  naming the file. raylib's own fallback, its default shader in place of one that failed,
  is never what a program gets without asking.

Still open, for the user: the materials (two APIs, and `material_map`'s copy), `i32` counts
beside `usize`, and where the glTF-to-raylib copying belongs. Which of these the binding's
generator, `dz bind` (T-0682), should do for every library, rather than raylib's binding by
hand, is part of the work.

## What is wrong

### More than one way to do one thing, with nothing saying which

- **Shaders.** `rl::Shader::load(vs, fs)`, `load_vertex`, `load_fragment` and
  `load_from_memory` (`src/shader.dz`) give a `Shader` that frees itself. `rl::gl_load_shader`,
  `gl_load_shader_program`, `gl_load_shader_program_ex` and `gl_unload_shader_program`
  (`src/gl.dz`, rlgl one to one) give a bare `u32` id, which nothing frees and no `Model`
  takes. Both sit in the one `rl::` namespace, one completion list, and nothing tells a user
  the `gl_` ones are the low level underneath the others. The same for uniforms:
  `Shader::set_value` and `gl_set_uniform`; and for drawing: `Model::draw` and `draw_ex`, which draw
  with the model's own materials, `Mesh::draw(&material, transform)` and `draw_instanced`,
  which take a standalone `Material`, and `gl_*` immediate drawing.
- **A model's shader.** `Model::set_shader(&shader)` sets every material's;
  `Model::set_material_shader(i, &shader)` one; `Material::set_shader` a `Material` of its
  own, which is not one of a model's (below).
- **Materials, twice.** A model's materials are reached by index on `Model`
  (`set_material_color(i, map, c)`, `set_material_texture`, `material_map`,
  `material_params`, `material_shader_id`), while a standalone `Material` has the same
  operations under other names (`set_color`, `set_texture`, `map`, `params`, `shader_id`).
  There is no way to get a model's material *as* a `Material`, so what is learned on one does
  not carry to the other.

### What reads a material cannot change it, and does not say so

`Model::material_map(i, .ALBEDO)` returns a `MaterialMap` by value, a copy, whose fields
`texture`, `color` and `value` are `pub`. `let mut map = model.material_map(0, .ALBEDO);
map.color = .RED` compiles and changes nothing the model draws. A view (`material_mut(i)`
returning something tied to the model, as `Model::mesh_mut` does for meshes) would make the
fields the way to change it; or the copy's fields should not be assignable. Either way the
reading and the writing should be one thing.

### A shader that failed to load is a shader that works

`rl::Shader::load("vert.glsl", "frag.glsl")` with files that are not there returns raylib's
default shader: raylib logs a `WARNING` and nothing else, and `Shader::is_valid` is true,
since the default shader is valid. In `test_cs` the shaders were in `src/` and the program
ran from the project's folder, so its model drew with the default shader: flat, and white,
the material's colour. Nothing in Dazzle said the files were missing. A `load` that can fail
should say so in its type (`Shader?` or fallible, as `gltf::Asset::load` is), and a program
that wants raylib's fallback can ask for it.

### Indices and counts in mixed types

`Model::material_count()` and `mesh_count()` are `i32`, and every `Model` method takes an
`i32` index, while Dazzle's loops, lists and slices count in `usize`: `for i in
0..model.material_count()` is `i32`, and indexing a `List` with it needs a cast. Raylib's
16-bit mesh indices mean a cgltf primitive's `u32` indices are converted by hand, each
program writing the same loop.

### Getting a cgltf mesh into raylib is the program's work

Every program that draws a glTF mesh with raylib writes the same twenty lines: positions,
normals and UVs each copied from `Vec3`/`Vec2` to `rl::Vector3`/`rl::Vector2` one at a time,
indices narrowed to `u16`, a `Mesh::from_vertices`, `set_normals`, `set_texcoords` (forgotten
in `test_cs` at first, which drew the model black: every vertex read the texture's corner),
`set_indices`, `Model::from_mesh`, and the transform converted again. Then a material's
texture from `base_color_image().bytes()` through `rl::Image::load_from_memory`. The two
bindings know nothing of each other, and `std`'s `Vec3` and raylib's `Vector3` are two types
of the same three floats. Somewhere (a third module, or an example both point to) should do
this once.

## Where the code is

| What | Where |
|---|---|
| The raylib binding (no local checkout; fetched to the git cache) | `dazzle-lang/raylib`, `src/shader.dz`, `src/model.dz`, `src/gl.dz`, `src/raylib.dz` (`MaterialMap`) |
| `Model::material_map`, `set_material_*`, `set_shader` | `src/model.dz`, `impl Model` (lines 86–270 at 0.3.3) |
| `Material`'s own methods | `src/model.dz`, `impl Material` (from line 453 at 0.3.3) |
| How the binding is generated, and what a regeneration keeps | T-0682, T-0691; `crates/dz/src/bind.rs` in this repository |
| The cgltf binding, and its mesh-to-raylib loops in the examples | `C:\Users\marco\Documents\OdinProjects\cgltf`, `examples/shapekeys`, `examples/viewer` |
