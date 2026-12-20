---
id: T-0741
title: Dear ImGui's core binding, dazzle-lang/imgui, with no backend
milestone: M7b
status: open
kind: feature
area: interop
---

**The user's call (2026-12-20):** a binding for Dear ImGui that can be used with SDL2 now
and with raylib and other backends later. So the core is a binding of its own,
`dazzle-lang/imgui`, which knows nothing of any window or renderer, and each backend is a
small binding over it (T-0742, T-0743), as raygui is over raylib. A git dependency is one
module per repository (spec §3.2), so a backend inside `imgui` would make every program
fetch and build what that backend needs.

Dear ImGui 1.93.1, built from its source (`imgui.cpp`, `imgui_draw.cpp`,
`imgui_tables.cpp`, `imgui_widgets.cpp`), its C++ header read as `examples/sdl3` reads it,
through the `extern "C"` wrappers `dz` writes (D-0146). The first draft by `dz bind
--strip-prefix` over `ImGui::`, then reviewed:

- **The context is a type that owns it**, `Context`, destroyed by its `drop`.
- **Widgets take what they change as `&mut`** (`checkbox("Loud", &mut loud)`), and labels
  as text ImGui hashes and does not keep.
- **What a renderer backend needs is reachable**: `get_draw_data()` and its lists,
  commands, vertices and indices, so a backend written in Dazzle is possible, not only
  ImGui's own C++ ones.
- **`begin`/`end` pairs** as ImGui has them; whether a scoped form is added is the user's
  call, asked once the draft is in use.

Done when it checks with nothing awaiting review, has tests (a frame run headless against a
font atlas built in memory, no backend), README, CI, `v0.1.0`, published.

## Where the code is

| What | Where |
|---|---|
| the binding | `https://github.com/dazzle-lang/imgui`, checked out beside this one as `../imgui` |
| ImGui's recipe today | `examples/sdl3/dazzle.toml`, `[cpp.libs.imgui]` |
| the generator, C++ classes and references | `crates/dz/src/bind.rs` (`ImVec2`, `ImGuiIO& GetIO()`) |
