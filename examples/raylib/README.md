# raylib

![A window saying Hello from Dazzle](screenshot.png)

The smallest windowed program: a [raylib](https://www.raylib.com) window, text, and a dot
that follows the mouse, in sixteen lines of Dazzle.

```bash
dz run examples/raylib
```

```dz
fn main() {
    rl::init_window(800, 450, "Dazzle + raylib")
    defer rl::close_window()
    rl::set_target_fps(60)

    while !rl::window_should_close() {
        rl::begin_drawing()
        rl::clear_background(rl::RAYWHITE)
        rl::draw_text("Hello from Dazzle", 190, 200, 40, rl::DARKGRAY)
        rl::draw_circle_v(rl::get_mouse_position(), 8, rl::MAROON)
        rl::end_drawing()
    }
}
```

## What it shows

- **raylib through its binding.** `rl` is [`dazzle-lang/raylib`](https://github.com/dazzle-lang/raylib), a
  module of Dazzle, fetched with git, that `dz bind` first wrote from `raylib.h`: each function spelt as
  Dazzle spells one, `rl::draw_text`, calling the header's `DrawText`. `RAYWHITE` is a macro
  in C, and Dazzle still knows it is a `Color`.
- **raylib compiled from its own source.** The binding's recipe names raylib's `.c` files
  and the system libraries each platform needs, and `dz` builds them: no CMake, no Make, no
  prebuilt binaries.
- **`defer`** closes the window however `main` ends.

For a whole game on top of this, see [`examples/breakout`](../breakout).
