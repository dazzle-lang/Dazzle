---
id: T-0957
title: A fetched package's `flags` can run a command and write outside the project
milestone: M22
status: done
kind: bug
area: packaging
filed: 2026-12-23
---

From the audit of 2026-12-23, B6 and B8: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-24, the user's call). A package fetched with `git` gives no `flags`: an error naming the
package and the flag, in every section of its recipes, whichever system it is for. A project's own recipes and
its `path` dependencies' keep them. What a package needed one for is a key of its own,
`language = "objective-c"`, on any recipe, or `"objective-c++"`. `flags = ["-x", "objective-c"]`, exactly, is read as that, since the
published raylib binding has it. The two examples that had it say `language` now.

Not covered: a fetched recipe with `cmake` still runs the library's own build, which is code of the
library's, as §15.1 says. And MSVC's `cl` is given `-x objective-c` as before, which it does not
know: `language` belongs in `target.macos`.

Test: `crates/dz_driver/tests/git_sources.rs`, `a_fetched_module_gives_the_compiler_no_flags`;
`crates/dz_project/tests/manifest_keys.rs`, `a_recipes_language_and_names_are_checked`.

## Where the code is

| What | Where |
|---|---|
| the refusal | `crates/dz_project/src/lib.rs`, `flags_are_its_own` |
| `language` | `crates/dz_project/src/lib.rs`, `LANGUAGES`, in the reading of a recipe's keys |
| which folder is a checkout | `crates/dz_project/src/fetch.rs`, `checkout_of` |

## What uses `flags` now

Counted on 2026-12-23, in this repository's examples and the bindings they fetch: one flag, for one system.

| Recipe | For | `flags` |
|---|---|---|
| `examples/box2d`, `sokol` | macOS | `-x objective-c`, so that `sokol.c` is read as Objective-C |
| `examples/sokol`, `sokol` | macOS | the same |
| the raylib binding, a fetched package | macOS | the same, for raylib's `rglfw.c` |

No other has any: the examples for SDL3, RGFW, stb, miniaudio and Jolt, and the SDL2 and ImGui
bindings (three packages); nor has any program under `tests/`. The spec's one example (§15.1) is the same flag.

So a fetched package needs that one at least. A list of allowed ones could be `-x` with a language and nothing more;
or a key of its own for it, `language = "objective-c"`, with no `flags` in a fetched package at all. A
project's own recipe, and a `path` dependency's, are its author's, and need no rule.
