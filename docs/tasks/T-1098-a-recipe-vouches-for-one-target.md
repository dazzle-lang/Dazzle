---
id: T-1098
title: A recipe's part for one target could not say same_thread
milestone: none
status: done
kind: feature
area: interop
filed: 2026-12-24
---

GAME-45 of `docs/audit-game-2026-12-24.md`. `[cpp.libs.em.target.web]` took `import` and none of the keys
that say what the imported functions may do, so `same_thread` for Emscripten's own loop had nowhere to
stand; and the desktop refused the recipe with DZ0003, "imports no header", its only `import` being the web's.

- A target's table takes `keeps`, `thread_safe`, `frees`, `spans`, `same_thread`, `static_text`, `owns` and
  `rename`. Lists add to the base table's. `thread_safe = true` or `false` replaces what the base says,
  so a library that is not thread-safe on one target can say so.
- The base tables are read before the targets', wherever they stand in the file. A target's `options`,
  which replace the base's, did not when its table came first.
- A recipe that imports for another target only is no error. Its key names nothing on this one, and a
  use outside an `#if` is told which flag it goes under.

Not covered: the names a table for another target vouches for are held to the headers only when that target
is built or checked, since its headers are read only then. `uses` is still the base table's alone.

Test: `a_recipe_vouches_for_one_targets_functions_in_its_table`.

## Where the code is

| What | Where |
|---|---|
| Which keys a target's table takes, and the order tables are read in | `cpp_config` in `crates/dz_project/src/native_keys.rs` |
| The recipe a key means, and the targets it imports for | `Workspace::recipe`, `Workspace::imported_for` in `crates/dz_project/src/lib.rs` |
| The recipe held to its headers | `import_headers` in `crates/dz_project/src/lib.rs` |
| The help for a use outside an `#if` | `unresolved` in `crates/dz_resolve/src/walk.rs` |
| The test | `crates/dz/tests/run/interop.rs` |
