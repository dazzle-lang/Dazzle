# Examples

Each folder is a complete Dazzle project, and most use a different C library, built from its
own source by `dz` and called directly, with no bindings or wrappers. Pick the library you want
to work with, copy its folder, and you have a project that already builds.

| | Example | Library | What it is |
|---|---|---|---|
| <img src="breakout/screenshot.png" width="200"> | [**breakout**](breakout) | [raylib](https://www.raylib.com) | A complete game: the rules in plain Dazzle, drawn with raylib |
| <img src="roguelike/screenshot.png" width="200"> | [**roguelike**](roguelike) | [raylib](https://www.raylib.com) | A dungeon crawler, the largest program here and still growing: generated levels, field of view, monsters that hunt and flee, a pack, spells, saved games, and an autopilot that plays it |
| <img src="sdl3/screenshot.avif" width="200"> | [**sdl3**](sdl3) | [SDL3](https://libsdl.org) | A real-time 3D scene: per-pixel lighting, soft shadows, fog and 400 000 blades of instanced grass in GLSL, with a [Dear ImGui](https://github.com/ocornut/imgui) panel to change it. A large C library built by its own CMake, and a C++ one called as it is written |
| <img src="imgui/screenshot.png" width="200"> | [**imgui**](imgui) | [Dear ImGui](https://github.com/ocornut/imgui) + [SDL 2](https://libsdl.org) | ImGui's demo window and a panel of the program's own, in an SDL 2 window drawn by OpenGL 3, through the bindings of SDL 2, ImGui and ImGui's backends |
| <img src="box2d/screenshot.gif" width="200"> | [**box2d**](box2d) | [Box2D](https://box2d.org) + [sokol](https://github.com/floooh/sokol) | Rigid-body physics: knock down a pyramid. Two C libraries in one project |
| <img src="sokol/screenshot.gif" width="200"> | [**sokol**](sokol) | [sokol](https://github.com/floooh/sokol) | A particle fountain with additive blending, on sokol_app, sokol_gfx and sokol_gl |
| <img src="stb/screenshot.png" width="200"> | [**stb**](stb) | [stb_image_write](https://github.com/nothings/stb) | A ray tracer that renders this image on the CPU and saves it as a PNG |
| <img src="rgfw/screenshot.gif" width="200"> | [**rgfw**](rgfw) | [RGFW](https://github.com/ColleagueRiley/RGFW) | A window with a plasma effect computed pixel by pixel, no GPU API |
| <img src="raylib/screenshot.png" width="200"> | [**raylib**](raylib) | [raylib](https://www.raylib.com) | The smallest windowed program: sixteen lines |
| 🔊 | [**miniaudio**](miniaudio) | [miniaudio](https://miniaud.io) | A synthesizer: an arpeggio and a bass line, generated sample by sample |
| `>_` | [**jolt**](jolt) | [Jolt Physics](https://github.com/jrouwe/JoltPhysics) | A ball dropped on a floor, without a window: a C++ library built by its own CMake, its classes, constructors and inheritance called as they are written |
| `>_` | [**ecs**](ecs) | none | Sparse-set component pools, mutable queries and deferred entity removal |
| `>_` | [**ownership**](ownership) | none | A growable array from scratch: `own`, the three special members, copies and moves |

## Running one

From the repository root:

```bash
dz run examples/box2d
```

Each manifest names its C library by its git repository and a release or commit, and `dz`
fetches it on the first build, at the commit the example's `dazzle.lock` pins, into a
per-user cache that every project shares (spec §15.1). That build also compiles the library
itself, which takes a few seconds for the larger ones; after that only what changed is
rebuilt.

## Using one as a template

1. Copy the folder somewhere of your own, `dazzle.lock` included.
2. `dz run .`

The `[cpp.libs.…]` table in each manifest is the whole integration: which files to compile,
with which defines, and which headers Dazzle reads. Each manifest says why every line is
there. [Spec §15](../docs/spec/15-c-interoperability.md) has the rest.

## Any other library

None of these libraries is special to Dazzle. A recipe for a library you choose is written
the same way:

```toml
[dependencies]
lib = { cpp = "mylib" }              # every file writes `lib::Something`

[cpp.libs.mylib]
root         = "vendor/mylib"
sources      = ["src/*.c"]           # or `header = "mylib.h"` for a single-header library
include_dirs = ["include"]
import       = ["mylib.h"]           # what Dazzle code can see
```

Its functions, structs, enums, constants and macros become a Dazzle module, read from the
header by libclang. C++ works the same way, classes and overloaded methods included.
