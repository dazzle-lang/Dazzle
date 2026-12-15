---
id: T-0683
title: "dz bind on the other example libraries: SDL3, ImGui, miniaudio, Jolt, sokol"
milestone: M7b
status: open
kind: feature
area: interop
---

The user's plan for T-0679 (2026-12-15): build `dz bind` on raylib until its binding is very
good, then try other libraries. Run it on each library `examples/` imports, `dz bind <key>
--path examples/<example>`, and fix what each shows the generator gets wrong, so that every
draft checks with one warning per function awaiting review and nothing else.

A first run on every library `examples/` imports (2026-12-15), each draft then checked:

| Example, key | Functions | Under review | The draft checks |
|---|---|---|---|
| box2d `b2` | 597 | 186 | clean |
| box2d `sk`, sokol `sk` | 334 | 133 | 33 `DZ0302`: a name defined twice, the binding's own and an export |
| sdl3 `sdl` | | | the source does not parse (`DZ0201`, `DZ0202`), so it was not formatted |
| sdl3 `gl` | 2 | 2 | clean |
| sdl3 `imgui` (C++) | 429 | 174 | `DZ0004` |
| miniaudio `ma` | 914 | 879 | one `DZ0439`: a function type returning a pointer, spelt out with no `in` |
| jolt `jolt` (C++) | 32 | 4 | 270 `DZ0301`, 27 `DZ0593`, 2 `DZ0302` |
| jolt `glue` | 30 | 6 | `DZ0004`, `DZ0702` |
| rgfw `rgfw` | 185 | 156 | clean |
| stb `stb` | 11 | 10 | clean |

Reproduce one with `dz bind <key> --path examples/<example> --out <scratch>` and `dz check
<scratch>`. What to expect of the libraries' reviews, from what raylib showed:

- **SDL3** returns handles (`SDL_Window*`, `SDL_Renderer*`) from nearly every constructor,
  so most of it is set apart; its review is spec §15.2's `Window` example, function by
  function. It is `#[main_thread]` throughout. Its structs of numbers (`SDL_FRect`,
  `SDL_Color`) become the binding's own.
- **Box2D** passes ids by value (`b2BodyId`, a struct of numbers), which the type rule calls
  plain, so most calls come out plain: check that a destroyed id used again is no memory
  error in Box2D (it checks its ids), or the plain calls are wrong.
- **miniaudio** is callbacks and structs the caller allocates (`ma_engine` by pointer):
  nearly everything set apart.
- **ImGui** (the sdl3 example's `imgui`) and **Jolt** are C++: overloads, methods,
  namespaces and default arguments are what the generator has not been written for. ImGui's
  functions take `const char*` labels and `bool*` out parameters.

Each library is one commit. A rule the generator learns from one of them is tested on the
small header of `a_binding_is_generated_from_a_header`, not only on the library.

## Where the code is

| What | Where |
|---|---|
| the generator | `crates/dz/src/bind.rs` |
| the libraries' recipes | `examples/*/dazzle.toml` |
| the test of the type rule | `a_binding_is_generated_from_a_header`, `crates/dz/tests/run.rs` |
