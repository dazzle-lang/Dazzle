---
id: T-0717
title: Files a web page downloads in the background while the program runs
milestone: M18
status: open
kind: feature
area: tooling
---

**Set aside by the user, 2026-12-16, as too much for now.** `[build] files`
([T-0716](T-0716-program-files-go-with-it-on.md)) is one list, and a page downloads all of it
before `main`, with a bar. That is what Godot's web export does, and Unity's by default, and
it is enough for a game of tens of MB. A game of 100 MB or more makes its player wait a
minute before its first frame; this is for that game, once one needs it.

**The design as discussed** (not settled: the user's call when it is taken up):

- A second list beside the first, so neither reads without context, for example
  `[files] start = [...]` and `background = [...]`, or `files` and `background_files`. What
  a program names in it is copied beside it on the desktop, as `files` is.
- On the web, each entry of it is a package of its own (Emscripten's `file_packager`,
  `loadPackage`), downloaded once `main` has started.
- A read of a file that has not come yet waits for it. With Asyncify, on by default, that
  suspends `main`: the tab stays responsive but the game's loop stops, no frames, until the
  file comes. The other way, a read that fails at once, would be a bug seen only on a slow
  connection, so waiting is the default.
- A game that would rather keep playing asks first, `File::ready(path) -> bool` or how much
  has come, and loads the file a later frame. On the desktop it is always ready.
- Without Asyncify (`asyncify = false`) a read cannot wait: it would fail, or the game must
  ask first; to settle.

## Where the code is

| What | Where |
|---|---|
| The list and its checks | `crates/dz_project/src/lib.rs` (`BuildConfig::files`, `program_files`) |
| The page's package | `crates/dz/src/cbuild.rs` (`--preload-file`) |
| The page and its bar | `crates/dz/src/web_page.html` |
| The desktop copy | `crates/dz/src/files.rs` |
| `File` | `crates/dz_project/src/std/io/file.dz`, its natives in `crates/dz_c/src/runtime.rs` |
