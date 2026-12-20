---
id: T-0754
title: A header type a binding shares through uses is blamed on the wrong module (DZ0311)
milestone: M7b
status: done
kind: bug
area: interop
---

Found 2026-12-20 while moving raygui onto raylib's binding (T-0750). `dazzle-lang/raygui` at
`4717662` (0.3.3), with its `rl` dependency pointed at `dazzle-lang/raylib` v0.4.0
(`5ea5932`), gives, while checking raylib's own `core` module:

```
error[DZ0311]: `matrix_to_c` is public, but `Matrix` comes from the private dependency `raygui`
error[DZ0311]: `matrix_from_c` is public, but `Matrix` comes from the private dependency `raygui`
```

`matrix_to_c(v: Matrix) -> native::Matrix` is `pub` in raylib's `core` so that its `gl`
module can call it. Its `native::Matrix` is raylib's header, which `core` imports as its
private `native`. raygui's recipe imports `raygui.h`, which includes `raylib.h`, with
`uses = ["raylib"]`, so raylib's declarations are the raylib binding's (D-0173). The error
names raygui as where `Matrix` comes from, which it is not: the type is `core`'s `native`'s,
and checked on its own (`dz check` in raylib's repository) the binding has no such error.
So the header type's owner is decided by whichever import reads the declaration last, or by
the program's root, and not by the recipe that carries it.

Valid code is refused, so this is a bug. Checking raylib's binding alone passes, and it fails
only as a dependency of a binding written over it, which is how raygui depends on it.

Done when raygui over raylib 0.4.0 or later reports no DZ0311 for `core`'s conversions, with
a workspace test here of a binding over a binding whose inner one has a public function
naming its private header's type, and the outer one importing the same header through
`uses`.

## Done (2026-12-20)

When several imports declare one C type, `dz_resolve`'s `unify_foreign_types` makes all of
them one symbol, the canonical one. It was the first import in module order that defined
the type, and raygui's import, which reads `raylib.h` through `raygui.h`, came before
raylib's `core`: `Matrix` was raygui's import's, so `core`'s `pub fn matrix_to_c(v: Mat4) ->
native::Matrix` exposed raygui's private import's type. raylib 0.3.3, one module, never met
it: its import came first.

- The canonical symbol is now the import's whose own header, one its recipe names in
  `import`, defines the type: `raylib.h` is `core`'s, so `Matrix` is `core`'s import's
  whatever the order. Else it is the first to define it, else the first to declare it, as
  before.
- `dz bind` relied on the old choice. Over a binding, a header type the two share was the
  new import's symbol, and `their_types` found the other binding's copy of it, `base::Box`,
  by looking among the new import's symbols. It now looks among the symbols of the imports
  whose headers it leaves to other bindings too, and `generate` writes the conversions for
  those copies (`a_binding_is_written_over_another_bindings_types` caught it).
- `a_header_type_is_the_binding_s_whose_header_it_is` (`crates/dz/tests/run.rs`): an inner
  binding with a `pub fn` returning its private header's struct, and an outer one importing
  a header that includes it, `uses = ["inner"]`. It gave the DZ0311 before the fix.
- raygui over raylib 0.5.0 checks with no DZ0311, and `dz bind native --out . --strip-prefix
  Gui` run again over it adds nothing.
- A limit: "its own header" is one the recipe names, not one that header includes. SDL's
  structs are in `SDL_video.h`, which no recipe names, so a type of it shared with another
  import still goes to the first that defines it. Nothing needs more yet.

## Where the code is

| What | Where |
|---|---|
| the canonical symbol of a type several imports declare | `crates/dz_resolve/src/lib.rs` `unify_foreign_types` |
| DZ0311, a public item exposing a private dependency's type | `crates/dz_resolve/src/walk.rs` `check_exported` |
| `dz bind` finding another binding's copy of a shared type | `crates/dz/src/bind.rs` `their_types`, `Gen::generate` |
| the tests | `crates/dz/tests/run.rs` `a_header_type_is_the_binding_s_whose_header_it_is`, `a_binding_is_written_over_another_bindings_types` |
