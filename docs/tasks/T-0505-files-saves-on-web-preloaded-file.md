---
id: T-0505
title: Files and saves on the web: a preloaded file system and IndexedDB
milestone: M18
status: open
kind: feature
area: std
---

**In the 0.5 plan** (set by the user on 2026-12-09), for the roguelike in a browser
([T-0506](T-0506-roguelike-in-browser.md)).

**What it is.** A page has no disk. A game reads its data (`examples/roguelike/game/data/`,
once its breeds and items are text) and writes its saves through `std`'s `File`. On the web,
data comes from files packed into the page at build time (Emscripten's `--preload-file`, a
virtual file system in memory), and anything written that should outlive the tab goes to the
browser's IndexedDB (Emscripten's IDBFS, flushed with `FS.syncfs`).

```toml
[web]
preload = ["game/data"]     # spelling to settle; the files a page carries
```

**Why it matters.** Without it, a game that reads a file or keeps a save builds for the web
and fails when it runs. Spec §19's M18 row names both.

**What it would take.** A manifest key naming what to preload (its spelling is the user's
call; it is a `dazzle.toml` key, §3.1, so a §21 row); the build passing it to `emcc`; a
directory that persists, mounted on IDBFS at start-up and synced after a write, so `File`'s
API stays as it is on the desktop. `#load` ([T-0441](T-0441-load-load-bytes-file-contents-as.md)),
in 0.5 too, is the other way: data compiled into the program needs no file system at all.

**Where the code is**

| Piece | Where |
|---|---|
| `File` and `Path` | `crates/dz_project/src/std/io/` |
| The manifest's tables | `crates/dz_project/src/lib.rs` |
