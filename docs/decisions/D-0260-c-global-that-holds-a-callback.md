---
id: D-0260
title: A `#[main_thread]` function stored in a C global
status: decided
---

**The owner decided it, 2026-12-24**, on a question of the audit of C interop.

**A `#[main_thread]` function stored in a C global asks for `same_thread` in the recipe, as passing it to a function
does.** `c::g_tick = on` was accepted, since §22.5 took a function pointer in a global for a loader's, Dazzle's to call. The
library may call the hook on any thread, as it may one it is handed. `same_thread = ["g_tick"]` names the global.

**Built 2026-12-24** (T-1195). What was chosen where this is silent:

- **Reading one is as before.** `c::g_tick` read is a `#[main_thread] unsafe fn(…)`, so a loader's function is still called on
  the main thread alone. Only what is stored is held to running on any thread.
- **`&mut c::g_tick` is refused** (`DZ0594`) unless the recipe names it: what is written through the reference is not seen to
  go there, and a generic's `&mut T` is one.
- **A field of a global struct is named as the field is**, `Hooks.tick`, for every `Hooks`; an array of them, `g_all`, by the
  array's name.
- **`none` clears one**, `c::g_tick = none`, which could not be written.
