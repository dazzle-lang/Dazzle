---
id: T-0696
title: raylib's and raygui's bindings reviewed whole, 0.2.0, and the examples on them
milestone: M7b
status: done
kind: feature
area: interop
---

The user's request (2026-12-15): review both bindings, raylib's and raygui's, by hand. 0.1.0
had reviewed raylib's types and left 184 functions under `#[review]`, and its plain calls,
the ones `dz bind` judged safe, had not been read against raylib's source at all.

## Done

- **Every plain call read against raylib 6.0's source**, and each run, with no window and
  with a hidden one, for every function the binding has, on ordinary, negative, zero, huge
  and NaN arguments (sweeps that generate one program calling each function by name). What
  raylib reaches past its memory with is checked in the binding, which panics saying why:
  - **drawing and the window, before `init_window` or after `close_window`**: 109 functions
    reached through raylib's null batch or GLFW's null window;
  - gamepads, buttons, axes and touch points, checked against the top only, and
    `GetGamepadAxisCount` against neither;
  - images: a size whose `width*height*bytes` overflows `int`, a rectangle `ImageFromImage`
    reads unclamped, a canvas offset, a blur wider than the image, a dither's bits, a format,
    a cubemap layout; a wave's format, written past what `WaveFormat` allocates;
  - a random range whose `max - min` overflows, a negative audio buffer size, a sphere's
    `rings + 2`, a window size of 0, which X11 ends the program over;
  - the default font: a `Font` that is it, which a failed load falls back to, read raylib's
    pointers after `close_window` freed them, so it now reads the font from raylib each time;
  - a music stream that did not load, which `SeekMusicStream` writes through.
- **The 184 reviewed**: 122 written as safe functions and 62 set apart, each with its reason in
  its `#[review]`. Pointers and counts are slices, arrays raylib allocates are copied into a
  `List` and freed, text it returns is a copied `String`. `Mesh`, `Model`, `Material`,
  `ModelAnimations` and `AudioStream` are types of the binding's own, freed in `drop`; a
  `Music` loaded from memory owns the data raylib streams from. Set apart: raylib's text and
  UTF-8 functions, which `String` and `std` do; callbacks, which raylib calls with a
  `va_list` or on the audio thread; `mem_*`; the automation event list, which raylib keeps;
  the sound alias; the window handle.
- **Slices and files at their edges**: every slice-taking function on an empty slice and on
  too few bytes, and every loader on a missing file, on junk, on half of a real file and on a
  real header over junk. Two more found and fixed: a TrueType font none of whose codepoints
  it holds (raylib's atlas read 95 glyphs from none; now built in the binding, falling back to
  the default font, with the table directory checked), and `export_data_as_code` on no data,
  which read `data[-1]`. Five formats are left trusted to be well-formed, in the README:
  raylib reads IQM, VOX and BMFont files past their end, and loops on M3D and XM, so checking
  them is parsing them.
- **raygui's controls check for a window**, as raylib's drawing does, and it depends on raylib
  0.2.0: raygui 0.2.0.
- **The examples, the agents' guide and the spec's example** depend on raylib 0.2.0.
- Two compiler bugs found on the way, filed: T-0694 (a C call inside `unsafe` escapes
  `#[main_thread]`) and T-0695 (a C++ import's type and the module's own of the same name get
  one C name).

## Where the code is

| What | Where |
|---|---|
| The binding | `https://github.com/dazzle-lang/raylib`, beside this checkout as `../raylib`; its checks in `src/checks.dz`, the 3D types in `src/mesh.dz` and `src/model.dz`, the stream in `src/stream.dz` |
| raygui's | `https://github.com/dazzle-lang/raygui`, as `../raygui` |
| What holds the binding here | `crates/dz/tests/run.rs`, `the_raylib_binding_checks_and_passes_its_tests`, at the commit `examples/raylib/dazzle.lock` pins |
