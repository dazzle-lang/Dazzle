---
id: T-0530
title: "Using a C library: the patterns the examples needed, documented"
milestone: none
status: open
kind: feature
area: llm-tooling
---

**What it is.** Split from T-0093 on 2026-12-10, when its recipe half (`header` as a list)
was built. Writing `examples/sokol` on 2026-10-24, an LLM lost a compile-and-retry round on
each of these, because neither the spec nor a diagnostic said what works. Check each still
holds before writing it up: some may have changed since.

- **A field of an imported C enum type against that enum's enumerator constant**:
  `e.type == sk::SAPP_EVENTTYPE_MOUSE_MOVE` was `DZ0514`, while RGFW's
  `event.type == rgfw::RGFW_keyPressed` works, because RGFW's field is a plain integer
  typedef. What works is `switch e.type { case SAPP_EVENTTYPE_MOUSE_MOVE { … } }` or
  `sk::sapp_event_type::SAPP_EVENTTYPE_MOUSE_MOVE`. §15.2 says each enumerator is also an
  untyped constant, but not that the constant does not compare with the enum's own type.
  `dz explain DZ0514`'s help, and the diagnostic's, could name the typed spelling when one
  side is an imported enum.
- **A Dazzle value handed to C as `void*` user data** takes two steps,
  `let p: ^mut T = &mut x` and then `unsafe { p as ^mut void }`, since
  `&mut x as ^mut void` parses as `&mut (x as ^mut void)`.
- **`Random::range(0.6, 1.0)` infers `f64`**, which then does not mix with an `f32`. The
  diagnostic says so clearly, so this one needs only an example.

**What it would take.** Documentation only, no language change: a "using a C library"
section in spec §15 (an appended `§15.N`, never a renumbering) with the patterns every
example needed: callbacks with user data, C enums, `void*`, a pointer checked once into a
reference, and freeing with `defer`. `examples/` (`sokol`, `rgfw`, `sdl3`, `box2d`) already
has working code for each, so the section quotes them. Then the help of `DZ0514` above.

## Where the code is

| What | Where |
|---|---|
| the C-interop spec the section joins | `docs/spec/15-c-interoperability.md` |
| `DZ0514`'s help and its `dz explain` text | `crates/dz_check/src/check/operators.rs` (comparison), `crates/dz_diag/src/explain.rs` |
| working code to quote | `examples/sokol/src/`, `examples/rgfw/src/`, `examples/sdl3/src/` |
