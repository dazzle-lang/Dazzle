---
id: T-0747
title: A C++ class two imports read loses the depended-on recipe's thread_safe
milestone: M7b
status: done
kind: bug
area: interop
---

Found writing ImGui's OpenGL 3 backend binding (T-0742): its import reads
`imgui_impl_opengl3.h`, which includes `imgui.h`, which the imgui binding's own import reads.
`ImVec2` is then one type, one canonical symbol (`unify_foreign_types`, spec §15.2): the first
import in module order that defines it, here the backend's. The checker described the class's
constructors and methods with that import's recipe alone, so imgui's `thread_safe =
["ImVec2::ImVec2"]` was lost, and the imgui binding's own `v2`, checked clean on its own,
was DZ0592 inside the backend's project. The same held for `keeps`, `owns`, `same_thread`
and the rest of a recipe's word on a class's members.

A class's members are now described with every declaring recipe's trust merged, by the
rule two recipes reading the same header already followed (`add_foreign`): either one
vouching is enough, and what either says keeps a pointer stays `unsafe`. That merge is now
`Trust::merge`, used by both.

`crates/dz/tests/run.rs` `a_class_two_imports_read_keeps_each_recipe_s_word_on_it` fails
without the fix with DZ0592.

## Where the code is

| What | Where |
|---|---|
| which symbol a shared C++ type is | `crates/dz_resolve/src/lib.rs` `unify_foreign_types` |
| the merged trust of a class's members | `crates/dz_check/src/lib.rs` `shared_trust`, used by `collect_foreign`'s struct arm for `foreign_methods` and `foreign_operators` |
| the merge | `crates/dz_project/src/lib.rs` `Trust::merge`, also `Workspace::add_foreign` |
| the test | `crates/dz/tests/run.rs` `a_class_two_imports_read_keeps_each_recipe_s_word_on_it` |
