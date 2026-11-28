---
id: T-0243
title: A hint and a dz fix for imgui::ImGui::x where ImGui is named bare
milestone: none
status: done
kind: feature
area: llm-tooling
where: `lift_namespaces` in `crates/dz_resolve/src/lib.rs` (which names a module lifts, in `ModuleNames.picks`); `resolve_head` and `check_members` in `crates/dz_resolve/src/walk.rs` (where a path through a dependency key reaches a namespace); `cmd_fix` in `crates/dz/src/main.rs` and the fixes `dz fix` applies
---

Planned for 0.3 by the user on 2026-11-17, when `dz fix` and the other tools are worked on.

**What is missing.** Since r141 (D-0109, T-0179) a `cpp` dependency's `namespaces` names a
header's namespace bare, `ImGui::Begin`, and the full path `imgui::ImGui::Begin` still
works. Nothing tells a program that still writes the full path that the short one exists.
The compiler knows: the path's first two segments are a dependency key and a namespace
that the same manifest lifts. It should say so, as a hint (not a warning: the full path is
valid and stays so), with a fix that drops the key, `imgui::ImGui::Begin` to
`ImGui::Begin`, which `dz fix` applies and the editor offers as a quick fix.

**Why it matters.** Code written before a manifest lifted the namespace, and code an LLM
writes from older examples, keeps the doubled path; a hint with a fix makes the short form
the one a project converges on without anyone searching for it.

**What it would take.** At a path whose head is a dependency key and whose next segment
reaches a namespace the module lifts (the same symbol in `ModuleNames.picks` under that
name), a diagnostic of a new code with a machine-applicable fix deleting `key::`. The
`[names]` choice of a declaration, `Vec2 = "std"` with `std::Vec2` written, is the same
situation and could share it.

**Done 2026-11-28.** `DZ0319`, a hint (`Severity::Help`, the editor's faint kind) at
`key::Namespace` where the module lifts `Namespace` and the bare name reaches the same
namespace from that file, with a certain fix deleting `key::`
(`Walker::hint_lifted_namespace` in `crates/dz_resolve/src/walk.rs`). A `[names]` choice
written in full, `std::Vec2`, is left alone: the choice exists because the bare name was
ambiguous, and writing the module there is a reasonable way to say which. Test:
`a_lifted_namespace_written_in_full_is_a_hint_with_a_fix` in
`crates/dz_driver/tests/namespaces.rs`.
