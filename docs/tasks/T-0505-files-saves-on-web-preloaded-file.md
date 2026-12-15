---
id: T-0505
title: Files and saves on the web: a preloaded file system and IndexedDB
milestone: M18
status: done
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

## Decided by the user (2026-12-15)

- **The files a page carries** are named in `[build.target.web]`, beside `asyncify`
  (T-0500): `preload = ["data"]`, folders and files relative to the manifest, read with
  `File` at the same paths as on the desktop. The root's counts.
- **Everything written outlives the tab**: the program's working folder is kept in
  IndexedDB and synced after each write, with nothing to configure. No `keep` list.

## Done (2026-12-15)

`preload = ["data"]` in `[build.target.web]` gives each entry to `emcc` as `--preload-file
<dir>/data@/data`: the page's working folder is `/`, so the program opens `data/...` as on
the desktop. An entry outside the project, or one not there, is DZ0004 at the manifest. The
build stamp records a preloaded folder by its files and a file by its bytes, so changing
only the data still rebuilds the page.

Everything written is kept (the user's call). The runtime's natives call three functions of
`dz`'s own JavaScript library, `web_saves.js`, linked with `--js-library`: a file closed or
flushed after a write goes into IndexedDB under its absolute path, a removed file or folder
leaves it, a made folder enters it. While the page starts, a run dependency reads the store,
and once every dependency is done (the preloaded files included) it writes the files back,
before `main`, so it needs no Asyncify and a save wins over a preloaded file of its path. Not
IDBFS: it syncs whole mounts, and a mount over the working folder would hide the preloaded
files. Under Node there is no IndexedDB and nothing is kept.

Tested by `tests/web/saves`, a page that reads a preloaded file and counts its runs in a
save: `a_web_build_keeps_what_it_writes` (the web job) runs it twice under Node with
`tests/web/indexeddb.js`, a stand-in for IndexedDB kept in a file, and twice without it;
`preload_names_what_the_project_has` holds the refusals on any target. Checked by hand in
Firefox 2026-12-15: two loads printed `runs 1`, then `runs 2`. Not checked in Chrome or
Safari, nor what a browser does when the store is full.

| Piece | Where |
|---|---|
| The key | `crates/dz_project/src/lib.rs` (`BuildConfig::preload`, `preload_paths`) |
| The link | `crates/dz/src/cbuild.rs` (`--preload-file`, `--js-library`, `WEB_SAVES`) |
| The JavaScript | `crates/dz/src/web_saves.js` |
| The natives that call it | `crates/dz_c/src/runtime.rs` (`DZ_WEB_KEPT`, `DZ_WEB_REMOVED`, `DZ_WEB_DIR_MADE`) |
| The stamp | `crates/dz/src/fresh.rs` (`try_write`) |
| Tests | `tests/web/saves/`, `tests/web/indexeddb.js`, `crates/dz/tests/run.rs` |
