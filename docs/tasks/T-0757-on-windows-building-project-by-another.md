---
id: T-0757
title: On Windows, building a project by another spelling of its path may wrap every C++ unit again
milestone: M15
status: open
kind: bug
area: tooling
---

Seen with T-0756, on Windows 10 with clang 22, on a game over the sdl2 and imgui bindings:
`dz build` in the project, then `dz build C:\…\project`, as the VS Code extension's F5 runs it
(`buildForDebugging` in `editors/vscode/extension.js`), wrapped all 2,858 C++ units again,
about 9 minutes, though the first spelling had just compiled them. Each spelling is cached
after its first build, so it costs once per spelling, but it costs minutes.

The wrappers' folder is named for a key of the compiler, its flags and the module
(`wrap.rs`, `build`), and the flags carry the include folders as `ws.cpp_flags` spells them.
The likely cause is that a folder is spelt from the path as given, so two spellings make two
keys. **Not reproduced on Linux** (2026-12-20): `examples/imgui` built as `dz build
examples/imgui`, by its absolute path, and from `examples/` as `imgui` wrapped nothing
again. So it may be particular to how Windows spells a path: a drive letter's case, `\\?\`
from `canonicalize`, backslashes against forward ones, or `..`.

To do: on Windows, build a project over imgui both ways and print the two keys' flags (or
diff the two folders' names under the cache's `wrap/`), to see which include folder differs
and how. Then spell the include folders one way before they go into the key, canonical
and without `\\?\`, so every spelling of the project's path is one key; a test that builds
one project by two spellings and finds the second wraps nothing holds it, on the `windows`
row.

## Where the code is

| What | Where |
|---|---|
| the wrappers' key and folder | `crates/dz/src/wrap.rs` `build` (`key`, `shared::wrap_dir`) |
| the include folders in the flags | `crates/dz_project/src/lib.rs` `Workspace::cpp_flags` |
| what F5 runs | `editors/vscode/extension.js` `buildForDebugging` |
