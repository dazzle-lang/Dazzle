---
id: T-0693
title: dz bind over another binding's types, and a recipe that uses a dependency's recipe, for raygui
milestone: M7b
status: done
kind: feature
area: interop
---

What is wrong or missing, why it matters, and where in the code it lives.

**Why (the user's call, 2026-12-15).** raygui is to be a binding of its own,
`dazzle-lang/raygui`, beside `dazzle-lang/raylib`, not a part of it. raygui is header-only
and its header includes `raylib.h`: its functions take raylib's `Rectangle` and `Color`. Two
things stood in the way, each built here.

## Done (2026-12-15)

1. **`uses` may name a dependency's recipe** (spec §15.1, r289): raygui's recipe, `uses =
   ["raylib"]`, compiles raygui against the recipe raylib's binding carries.
   `check_uses` (`crates/dz_project/src/lib.rs`) checks the name once every manifest is
   read, among the recipes of every module the manifest reaches; `build_libraries`
   (`crates/dz/src/native.rs`) takes their include dirs from there.
2. **`dz bind` over another binding** (spec §15.2), `their_types` in `crates/dz/src/bind.rs`:
   declarations from a header a dependency binding reads are left to it; a type of it is
   spelt as that binding spells it (its copy converted field by field, its exports as they
   are when they are enums, a struct holding a pointer or a type it owns set apart); the
   dependency is copied into the binding's manifest, `pub = true`, a `path` re-rooted.
   Only a binding's headers count: one the project imports itself (Jolt's `glue` beside
   `jolt`) stays this binding's.
3. **`--strip-prefix Gui`** makes `GuiButton` `gui::button`.
4. Found on raygui, fixed in the same change: `dz bind` fetches the project's git sources,
   as a build does (it read the project as an editor does, offline, and said a
   dependency it had not fetched was not one); a pointer `spans` pairs with a length is
   the slice it is, `&mut []i8`, passed as it is, and a result is tied to it with `in`;
   and only the conversions of another binding's copies this binding names are written.

`a_binding_is_written_over_another_bindings_types` (`crates/dz/tests/run.rs`) holds all
three, and runs a program on both bindings. raygui 5.0's draft over raylib's binding:
61 functions, 29 plain calls and 32 set apart, checking with nothing else; every example
library's draft is as it was, and raylib's binding comes out the same. Its review, against
raygui 5.0's source, left 5 under review, and a program on it ran on X11 with every
control taking its input (button, check box, slider, text box, toggle group, color
picker): `dazzle-lang/raygui`.

## Where the code is

| What | Where |
|---|---|
| `uses` across manifests | `check_uses`, `crates/dz_project/src/lib.rs`; `build_libraries`, `crates/dz/src/native.rs` |
| another binding's types | `their_types`, `repath`, and `theirs`/`theirs_owned` in `crates/dz/src/bind.rs` |
| the prefix | `Gen::spelt`, `crates/dz/src/bind.rs` |
| fetching | `Loaded::fetching`, `crates/dz/src/project.rs` |
| the test | `a_binding_is_written_over_another_bindings_types`, `crates/dz/tests/run.rs` |
