---
id: T-0763
title: The imgui binding has no font config (merge mode, glyph ranges) and no mouse wheel or mouse delta
milestone: M7b
status: open
kind: feature
area: interop
---

Found 2026-12-20 porting project-eve's `dui` sprite editor (Odin, Dear ImGui) to a Dazzle
game over `dazzle-lang/imgui` v0.1.0 and its SDL 2 and OpenGL 3 backends. Checked again on
the binding's `master` that day (7702d57): still missing.

**What it is.** Two pieces of ImGui an editor uses that the binding does not reach:

1. **A font's config.** `Context::add_font_from_file(path, size)` and
   `add_font_from_memory(data, size)` take no `ImFontConfig` and no glyph ranges. An icon
   font (Lucide, Font Awesome, Material Symbols) is added by *merging* it into the text
   font: `MergeMode = true` and a range such as `{0xE000, 0xF000}`. Usually also
   `GlyphMinAdvanceX`, `GlyphOffset` and `PixelSnapH`, so icons sit on the text's line.
   Without it there is no way to show `ICON_FOLDER " assets"` as one label.
2. **`ImGuiIO`'s `MouseWheel` and `MouseDelta`.** A canvas that zooms on the wheel and a panel
   resized by dragging its edge read both. The binding has `mouse_pos`, `is_mouse_dragging`
   and `MOUSE_WHEEL_X`/`_Y` as `Key`s, but not the wheel's amount this frame or the mouse's
   movement.

**Why it matters.** Both are in nearly every ImGui tool a game ships: an icon font in its
menus, a zoomable canvas in a sprite, tile or node editor. The game wrote a 20-line C++ shim
with a recipe of its own (`uses = ["imgui"]`). It works, but each user writes it again, and
it needs a C++ compiler where the binding otherwise hides one:

```cpp
ImFont *burden_im_add_icon_font(const char *path, float size) {
    static const ImWchar ranges[] = {0xe000, 0xf000, 0};
    ImFontConfig cfg;
    cfg.MergeMode = true;
    cfg.PixelSnapH = true;
    cfg.GlyphMinAdvanceX = size;
    cfg.GlyphOffset = ImVec2(0, size * 0.2f);
    return ImGui::GetIO().Fonts->AddFontFromFileTTF(path, size, &cfg, ranges);
}
float burden_im_mouse_wheel(void) { return ImGui::GetIO().MouseWheel; }
float burden_im_mouse_delta_x(void) { return ImGui::GetIO().MouseDelta.x; }
```

**What it would take.** In `dazzle-lang/imgui`, binding work only:
- A `FontConfig` struct with defaults (merge, pixel snap, oversampling, glyph offset, min and
  max advance, and ranges as `&[]u32` pairs copied into storage the atlas keeps).
- `add_font_from_file` and `add_font_from_memory` taking it as a defaulted last argument.
- `mouse_wheel() -> Vec2` and `mouse_delta() -> Vec2` beside `mouse_pos`.
- In the shim: one `dzim_` function for the font and a read of the two `ImGuiIO` fields.
  The ranges must outlive the atlas build, as ImGui requires.
- A tagged release after it, so a project's `version = "0.1.x"` gets it.
