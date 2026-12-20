---
id: T-0743
title: ImGui on raylib, dazzle-lang/imgui-raylib
milestone: M7b
status: open
kind: feature
area: interop
---

**The user's words (2026-12-20):** "I want to be able to also use imgui with raylib and
other backends later on". Later, after T-0740 to T-0742: a binding `dazzle-lang/imgui-raylib`
over `imgui` (T-0741) and `raylib`, both `pub`, which feeds raylib's input to ImGui and draws
ImGui's draw data with raylib, as rlImGui (`raylib-extras/rlImGui`, C++) does.

To be decided when it is started: bind rlImGui's source as it is, or write the backend in
Dazzle over the `imgui` binding's draw data and rlgl, which T-0741 makes reachable so that
it is possible. Neither changes the `imgui` binding.

## Where the code is

| What | Where |
|---|---|
| the binding | `../imgui-raylib` (`dazzle-lang/imgui-raylib`), not yet made |
| what it sits on | `../imgui` (T-0741), `../raylib` (`dazzle-lang/raylib`) |
