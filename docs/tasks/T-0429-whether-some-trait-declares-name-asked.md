---
id: T-0429
title: Whether some trait declares a name is asked of every module, so a kept layer can say what checking afresh does not
milestone: M9
status: done
kind: bug
area: editor
where: `dz_check/src/check.rs`, `assoc_item`; `dz_resolve/src/lib.rs`, `Resolution::some_trait_declares`, `resolve_from`; `dz_resolve/src/walk.rs`, the `some_trait_declares` call
---

Found by T-0023 (2026-12-06). `Type::name`, where the type has no member `name`, may be a
trait's function with no receiver (spec §7.6, D-0123): resolution leaves the path to the
checker when *some trait in the program* declares a function `name`, and the checker reports
it as not a value (`DZ0305`) under the same condition. Both ask every module
(`Resolution::some_trait_declares` scans every symbol), so whether a dependency's body is
told one thing or another depends on a trait declared in a module that comes *after* it, in
a later layer. That breaks what layers rely on: a layer is checked from its own modules and
those below it, and the editor keeps it while they do not change (T-0023 stage 5).

**What goes wrong.** A dependency `libs/conjured` has `fn grab() { let _f = Thing::conjure }`,
where `Thing` has no member `conjure`; the root has no trait. Analysed, the dependency's layer
is kept. Then a `trait Conjure { fn conjure() -> Self }` is added to the root: checked afresh,
the dependency's body now says "`Thing` has no member `conjure` … is not a value"; the kept
layer, made when no trait declared it, says nothing at all. The program is accepted by the
editor and rejected by `dz check`. (In call position, `Thing::conjure()`, both say `DZ0305`,
with different help, so the difference is not seen there.)

Resolution's walk has the same dependence. T-0023 guards it in the editor: a walk whose
paths were left to the checker because some trait declares the name is kept only when every
such name is declared by a trait below the layer's end (`trait_fns` in `resolve_from`). The
checker has no such guard.

**The fix.** Ask only the traits a module can see from its layer: those whose module comes
before the asking module's layer end (`Workspace::layer_ends`), in both the resolver
(`walk.rs`) and the checker (`assoc_item`). An earlier layer can never call a later layer's
trait function anyway: its bodies are checked before any later layer's `impl` is known
(`check_layered`), so `Thing::conjure()` in the dependency is rejected either way. That
changes only which help a program the language already rejects is given, and which phase
gives it; no valid program changes. Then
`trait_fns` and its check in `resolve_from` can go: a walk depends only on its own layer and
those below.

**Test.** `crates/dz_driver/tests/editor_caches.rs`: in
`a_walk_a_later_module_decides_is_walked_again`, use the value form
(`let _f = Thing::conjure`) as well as the call; the kept analysis's diagnostics must equal a
fresh one's both ways round. Today that assertion fails with the value form.

Done when the dependency's diagnostics depend only on its own layer and those below, and the
test above passes.

**Done 2026-12-06.** Both phases ask only the traits below the asking module's layer end,
`Workspace::layer_end`, passed to `Resolution::some_trait_declares`. `trait_fns` and its check
in `resolve_from` are gone. The test, renamed `a_later_module_trait_does_not_change_a_dependency`,
has the value form; it fails when resolution asks every module. The checker's own question is
now reached only after resolution found such a trait below the layer, so the two agree.

## Where the code is

| What | Where |
|---|---|
| The question, over every symbol | `crates/dz_resolve/src/lib.rs`, `Resolution::some_trait_declares` |
| The resolver asking it | `crates/dz_resolve/src/walk.rs`, the `is_type && self.r.some_trait_declares` branch |
| A kept walk: one that said nothing | `crates/dz_resolve/src/lib.rs`, `resolve_from`, `silent` |
| The checker asking it | `crates/dz_check/src/check.rs`, `assoc_item` |
| A module's layer end | `Workspace::layer_end`, `crates/dz_project/src/lib.rs` |
| Layers and where each ends | `crates/dz_project/src/lib.rs`, `Workspace::layer_ends`; `crates/dz_check/src/lib.rs`, `check_layered` |
| The test to extend | `crates/dz_driver/tests/editor_caches.rs`, `a_later_module_trait_does_not_change_a_dependency` |
