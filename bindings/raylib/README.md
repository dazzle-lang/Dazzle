# raylib's binding

[raylib](https://www.raylib.com) 6.0 for Dazzle, spelt as Dazzle spells it: `rl::draw_text`
calls the header's `DrawText`, and each function's doc comment names the one it calls. A
program depends on it by path, as [`examples/raylib`](../../examples/raylib) does:

```toml
[dependencies]
rl = { path = "../../bindings/raylib" }
```

raylib itself is this module's private dependency, `native`, built by `dz` from the recipe in
[`dazzle.toml`](dazzle.toml) for Windows, Linux, macOS and the web.

`dz bind` wrote the first draft from `raylib.h` (spec §15.2). What has been reviewed since:

- **`Image`, `Font`, `Sound`, `Music`, `Wave` and `Shader` are types of this module**, each
  owning the library's value and freeing it in `drop`, with their functions as methods:
  `rl::Image::load("hero.png")`, `image.flip_horizontal()`, `font.draw_text_ex(…)`. A font
  and a shader are freed through the window's GL context, and a sound and a music stream
  through the audio device, so one still in scope after `close_window` or
  `close_audio_device` is left to the process's end rather than freed through what is gone.
- **`Vector2` and `Vector3` have operators and `std`'s math**, `a + b`, `v.normalized()`,
  `v.to_vec2()`, and `Rectangle` and `Color` a few methods, in [`src/vector.dz`](src/vector.dz),
  written by hand and tested by `dz test bindings/raylib`.
- **A C `long` is an `i64`**, which holds it on every system: it is 32 bits on Windows and
  the web, and 64 elsewhere.

What is not reviewed is still under `#[review]`, and a program that calls it does not
compile. `dz check bindings/raylib` lists every one, with what it asks: pointers to an
unknown number of values, and the types that hold them, `Mesh`, `Model`, `Material`, the
audio stream, and a sound alias, which must not outlive the sound it shares samples with.
