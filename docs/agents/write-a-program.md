# Writing a program in Dazzle

For an agent or a person asked to **write a program in Dazzle**. If you are working on the
compiler itself, this is not for you: `CLAUDE.md` at the repository root is.

Do not write your program inside a checkout of this repository, and do not follow that
repository's `CLAUDE.md`: it is about building the compiler.

## 1. Get `dz`

```text
dz doc
```

If that prints a list of topics, you are ready. If `dz` is missing, install the latest
release, which needs no Rust (Linux and macOS, then Windows):

```text
curl -fsSL https://dazzle-lang.github.io/install.sh | sh
irm https://dazzle-lang.github.io/install.ps1 | iex
```

If `dz doc` says `unknown subcommand`, that release is older than this guide. Build the
current compiler, which needs Rust (`cargo`), outside your project:

```text
git clone --depth 1 https://github.com/dazzle-lang/Dazzle ~/.dazzle/src
cargo install --locked --path ~/.dazzle/src/crates/dz --root ~/.dazzle
```

`dz` is then `~/.dazzle/bin/dz`. It writes C and needs a C compiler, `cc`, `clang` or `gcc`
(a release of `dz` carries TCC, which builds a debug build without one), and to use C
libraries it needs `libclang`; the installer says how to get them.

## 2. Make the project

In a folder of your user's, not in `~/.dazzle`:

```text
dz new --agent mygame
cd mygame
dz run
```

`--agent` adds `AGENTS.md`, `CLAUDE.md` and a skill that tell you the language. In Claude
Code the skill's folder also connects `dz lsp`, so definitions, references and each edit's
errors come to you, once the project's folder is trusted and `dz` is on `PATH`.

## 3. Read the primer before writing

```text
dz doc primer
```

Dazzle looks enough like C++ and Rust that guessing from them writes code that does not
compile. The primer is one page of whole programs and a table of what differs.

## 4. Work

| To | Run |
|---|---|
| check | `dz check`, or `dz check --format=json` |
| understand an error | `dz explain DZ0415`, and `dz doc §6.7` for a section it cites |
| apply the certain fixes | `dz fix` |
| find a function's signature | `dz api File`, `dz api search split`, `dz api rl::DrawText` |
| find where a name is used | `dz query references Player::health` |
| rename it | `dz rename Player::health hp` |
| test, run | `dz test`, `dz run` (`dz test --format=json` for a tool) |
| format | `dz fmt` (every file of the project), `dz fmt src/main.dz` |
| look something up | `dz doc search hash map`, `dz doc §9.4` |
| copy a working program | `dz examples`, `dz examples show ecs` |

Fix every error and warning, then add a `#[test]` for what you wrote.

## A window and drawing: raylib

`dz` builds a C library from its sources, as here, or with its own CMake (`cmake = "."` in
place of `sources`, as `dz examples show sdl3` does for SDL). This `dazzle.toml` fetches raylib the
first time and pins it in `dazzle.lock`; after that the build needs no network. On Linux it
needs the X11 and OpenGL development packages (`libx11-dev`, `libgl1-mesa-dev` and the
Xrandr, Xinerama, Xcursor and Xi ones).

```toml
[module]
name    = "mygame"
sources = ["src/**/*.dz"]

[dependencies]
rl  = { cpp = "raylib" }
std = { open = true }

[cpp.libs.raylib]
git          = "https://github.com/raysan5/raylib"
version      = "6.0"
root         = "src"
sources      = ["*.c"]
include_dirs = [".", "external/glfw/include"]
defines      = ["PLATFORM_DESKTOP", "GRAPHICS_API_OPENGL_33"]
import       = ["raylib.h"]

[cpp.libs.raylib.target.windows]
link_libs = ["opengl32", "gdi32", "winmm", "user32", "shell32"]

[cpp.libs.raylib.target.linux]
defines   = ["_GLFW_X11"]
link_libs = ["GL", "m", "pthread", "dl", "rt", "X11"]

[cpp.libs.raylib.target.macos]
flags      = ["-x", "objective-c"]
link_libs  = ["m", "pthread", "dl"]
frameworks = ["Cocoa", "IOKit", "CoreVideo", "CoreFoundation", "OpenGL"]

[build]
output = "executable"
```

Text for raylib ends in a zero byte: pass a literal as it is, and a `String` as
`hud.as_cstr()`. The first build compiles raylib, and `dz test` compiles its own copy once.

```dz
fn main() {
    rl::InitWindow(800, 450, "Dazzle + raylib")
    defer rl::CloseWindow()
    rl::SetTargetFPS(60)

    while !rl::WindowShouldClose() {
        rl::BeginDrawing()
        rl::ClearBackground(rl::RAYWHITE)
        rl::DrawText("Hello from Dazzle", 190, 200, 40, rl::DARKGRAY)
        rl::DrawCircleV(rl::GetMousePosition(), 8, rl::MAROON)
        rl::EndDrawing()
    }
}
```

`examples/breakout` is a whole game on raylib (`dz examples show breakout`); it builds raylib
from this repository's copy, so give its recipe the `git` lines above.

## When something is wrong with Dazzle itself

An error from the C compiler in a build is a compiler bug, not yours. Say so to your user, with the code that
causes it, rather than working around it silently.
