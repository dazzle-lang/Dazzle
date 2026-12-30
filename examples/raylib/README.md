# raylib

![A window saying Hello from Dazzle](screenshot.png)

The smallest windowed program: a [raylib](https://www.raylib.com) window, text, and a dot
that follows the mouse, in sixteen lines of Dazzle.

```bash
dz run examples/raylib
```

```dz
on start() {
    // The window is a value, closed when it goes out of scope; a failure to open one says why.
    let mut window = rl::Window::open(800, 450, "Dazzle + raylib") or { e ->
        eprintln!("{}", e.message)
        return
    }
    window.set_target_fps(60)

    while !window.should_close() {
        // The frame ends when `d` goes out of scope, at the end of each pass.
        let d = window.begin_drawing()
        d.clear_background(.RAYWHITE)
        d.draw_text("Hello from Dazzle", 190, 200, 40, .DARKGRAY)
        d.draw_circle_v(rl::get_mouse_position(), 8, .MAROON)
    }
}
```

## What it shows

- **raylib through its binding.** `rl` is [`dazzle-lang/raylib`](https://github.com/dazzle-lang/raylib), a
  module of Dazzle, fetched with git, that `dz bind` first wrote from `raylib.h`: each function spelt as
  Dazzle spells one, `d.draw_text`, calling the header's `DrawText`. `RAYWHITE` is a macro
  in C, and Dazzle still knows it is a `Color`.
- **raylib compiled from its own source.** The binding's recipe names raylib's `.c` files
  and the system libraries each platform needs, and `dz` builds them: no CMake, no Make, no
  prebuilt binaries.
- **What raylib hands out is a value.** The window closes when `window` goes out of scope,
  however `main` ends, and a frame ends when `d` does, so neither can be left open.

For a whole game on top of this, see [`examples/breakout`](../breakout).
