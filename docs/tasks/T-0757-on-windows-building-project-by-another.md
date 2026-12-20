---
id: T-0757
title: Building a project by another spelling of its path wraps every C++ unit again
milestone: M15
status: done
kind: bug
area: tooling
---

Seen with T-0756, on Windows 10 with clang 22, on a game over the sdl2 and imgui bindings:
`dz build` in the project, then `dz build C:\…\project`, as the VS Code extension's F5 runs it
(`buildForDebugging` in `editors/vscode/extension.js`), wrapped all 2,858 C++ units again,
about 9 minutes, though the first spelling had just compiled them. Each spelling is cached
after its first build, so it costs once per spelling, but it costs minutes.

**The cause, found on Windows (2026-12-20), and not Windows's.** The two builds' stamps in
the game's `build/c/obj/dz/` differ in their `entry` line: `.` for `dz build`, the absolute
path for F5's. A manifest's folder is the manifest's path as given,
`manifest_path.parent()` (`root_dir` in `load_module`, `crates/dz_project/src/lib.rs`), so a
recipe's folders are spelt from it: `cpp_section` joins each to that base and `normalize`s
it, which drops the `.` and leaves `vendor\glad\include` relative for one spelling and
`C:\…\project\vendor\glad\include` for the other. The game has three recipes of its own with
`include_dirs` (glad, a loader shim, stb_image). Its four wrapped libraries' keys take their
include folders from `ws.cpp_flags(ws.root)` (`wrap.rs`, `build`): every folder of every
module the *root* reaches, the project's own among them. So the project's spelling is in
every library's key: two spellings, two keys, everything wrapped twice. SDL's installed
headers, which CMake spells absolute either way, were the same in both stamps.

That is why Linux did not show it: `examples/imgui` has no recipe of its own with an include
folder, so nothing spelt from the entry path reaches its keys. Any project that has one
should show it, on any system.

**The same key costs more than F5's spelling.** Since every library's key carries the root
project's folders, and so its absolute path for an absolute build, two projects over the same
binding never share its wrappers: a copy of the game in another folder wrapped all 2,858
again (about 8 minutes), against T-0352's "another project importing the same library …
compiles nothing". And a project that adds, removes or moves a recipe of its own, or one of
its folders, wraps every C++ library again, though no wrapper's text or headers changed.

**What it would take.** Two parts, each worth doing alone:

1. Spell every manifest's folder one way when it is read: the manifest's directory made
   absolute (and canonical, without `\\?\`) before `cpp_section` joins anything to it, so
   `dz build`, `dz build <absolute path>` and a build from a parent folder all see the same
   folders. This alone fixes F5's case.
2. Key each library's wrappers on what its own units are compiled against: the folders and
   defines of the modules the *wrapped* module reaches, `ws.cpp_flags(module.id)`, not the
   root's. Those are also the right flags to compile them with, since a wrapper includes only
   its own library's headers, and every project over a binding could then share one folder
   of wrappers, as T-0352 meant. Check first that no binding needs a define only the root
   gives (a root's `[cpp] defines` that a library's headers read); if none does, say in
   §15.1 that a root's `[cpp]` does not reach a dependency's wrappers.

A test: one project over a C++ library, with a recipe of its own that has `include_dirs`,
built as `dz build` and then by its absolute path, finds the second wraps nothing; and two
copies of a project in different folders share one `wrap/` folder.

## Done (2026-12-20)

Both parts, each enough for F5's case alone:

- **One spelling of a folder.** `Workspace::cpp_flags` spells every include folder absolute,
  `.` and `..` collapsed (`absolute` beside `normalize`; links resolved too, below). Every
  cache keyed by those flags, the wrappers', the header import's and the libraries'
  objects', then has one key whichever way the project was named.
- **A library's wrappers are keyed and compiled by the flags its header was read with.**
  `Foreign` keeps them (`flags`, the importing module's `cpp_flags`, as the import used), and
  `wrap::build` compiles each module's units under its own, no longer the root's. A project's
  own recipes no longer reach a binding's wrappers, so two projects over one binding share its
  folder of wrappers, as T-0352 meant, and adding a recipe of one's own wraps nothing again.
  No binding needed a define only the root gives: the header was never read with one.
- `a_project_s_wrappers_are_compiled_once_by_any_spelling_of_its_path` (`crates/dz/tests/
  run.rs`): `tests/run/cppthrow`, whose recipe has an include folder, built by a relative path
  and then its absolute one, in a cache of its own; the second wraps nothing. It failed before
  the fix on Linux too, as this task's cause said it would.
- **A third spelling, through a symbolic link** (found by macOS CI the same day). macOS's
  temporary folder is `/var/…`, a link to `/private/var/…`, and a working folder comes back
  with links resolved, so the project named from inside it and by its path were still two
  folders, and the test failed there alone. `absolute` now resolves links when the folder
  exists (`canonicalize`, its Windows `\\?\C:\` taken off by `without_verbatim`, a
  `\\?\UNC\` share left as it is), and falls back to the lexical form when it does not. The
  test builds through a link on every Unix, so Linux catches it too; it failed there before.


## Where the code is

| What | Where |
|---|---|
| the wrappers' key and folder | `crates/dz/src/wrap.rs` `build` (`ws.cpp_flags(ws.root)`, `key`, `shared::wrap_dir`) |
| a manifest's folder, as given | `crates/dz_project/src/lib.rs` `load_module` (`root_dir`) |
| a recipe's folders joined to it | `crates/dz_project/src/lib.rs` `cpp_section`, `normalize` |
| the include folders in the flags | `crates/dz_project/src/lib.rs` `Workspace::cpp_flags` |
| what F5 runs | `editors/vscode/extension.js` `buildForDebugging` |
