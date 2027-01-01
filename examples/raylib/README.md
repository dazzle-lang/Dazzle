# raylib

![A window saying Hello from Dazzle](screenshot.png)

The smallest windowed program: a [raylib](https://www.raylib.com) window, text, and a dot
that follows the mouse.

```bash
dz run examples/raylib
```

```dz
/// What the program keeps from one frame to the next. The window closes when it is dropped.
struct Game {
    pub window: rl::Window
}

on start() !-> Game {
    // A failure to open the window ends the program and says why.
    let mut window = rl::Window::open(800, 450, "Dazzle + raylib") or return
    window.set_target_fps(60)
    return Game{ window: window }
}

on tick(game: &mut Game) -> Flow {
    if game.window.should_close() {
        return .Stop
    }
    // The frame ends when `d` goes out of scope, at the end of the tick.
    let d = game.window.begin_drawing()
    d.clear_background(.RAYWHITE)
    d.draw_text("Hello from Dazzle", 190, 200, 40, .DARKGRAY)
    d.draw_circle_v(rl::get_mouse_position(), 8, .MAROON)
    return .Continue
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
- **What raylib hands out is a value.** The window closes when the program's state, `Game`,
  is dropped, however the program ends, and a frame ends when `d` goes out of scope, so neither can be left open.
- **A program of events.** `on start` makes the state and `on tick` draws one frame, so `dz dev examples/raylib`
  puts new code into the open window.

For a whole game on top of this, see [`examples/breakout`](../breakout).
