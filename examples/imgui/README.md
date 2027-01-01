# imgui

![A Dazzle panel and ImGui's demo window over a striped background](screenshot.png)

[Dear ImGui](https://github.com/ocornut/imgui) in an [SDL 2](https://libsdl.org) window,
drawn by OpenGL 3: a panel whose colour and slider change the background, and ImGui's demo
window. Escape, or closing the window, quits.

```bash
dz run examples/imgui
```

```dz
on tick(app: &mut App) -> Flow {
    loop {
        let e = app.platform.poll_event() or break
        // …`return .Stop` on `QuitEvent`, or on Escape where ImGui does not want the keyboard
    }
    app.renderer.new_frame()
    app.platform.new_frame()
    app.ctx.new_frame()
    if imgui::begin("Dazzle") {
        imgui::color_edit3("background", &mut app.background)
        imgui::slider_float("stripes", &mut app.stripes, 1, 24, "%.0f")
    }
    imgui::end()
    let data = app.ctx.render()
    app.renderer.render(&data)
    app.window.gl_swap()
    return .Continue
}
```

## What it shows

- **Four bindings, one program.** [`sdl2`](https://github.com/dazzle-lang/sdl2) is SDL 2,
  [`imgui`](https://github.com/dazzle-lang/imgui) ImGui's core, and
  [`imgui-sdl2`](https://github.com/dazzle-lang/imgui-sdl2) and
  [`imgui-opengl3`](https://github.com/dazzle-lang/imgui-opengl3) ImGui's own backends,
  each a module of Dazzle fetched with git. Each function is spelt as Dazzle spells one,
  `imgui::slider_float`, calling ImGui's `SliderFloat`.
- **What a widget changes is `&mut`**: the colour is a `[3]f32` and the slider an `f32` of
  the program's own, and a format that would read past the value is refused.
- **The backends are values**, fields of the `App` that `on start` returns. They come after the context in it, so they are
  dropped before it: a struct drops its fields from the last to the first. Dropping the context first would panic, saying so.
- **The window is for changing while it runs**: start it with `dz dev examples/imgui --watch`, and each file saved is in the
  next frame, with the panel as it was left.
- **The background is ImGui's**: `imgui::background_draw_list()` fills the window under
  every other, so the program makes no OpenGL call of its own.

The [`sdl3`](../sdl3) example calls SDL 3 and ImGui through `import cpp` directly, with no
binding.
