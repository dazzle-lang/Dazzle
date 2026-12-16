---
id: T-0736
title: "A build's files per target: [build.target.<os>] files, so a page ships assets/web and a desktop assets/desktop"
milestone: M18
status: open
kind: feature
area: build
---

Asked 2026-12-16 by the user, making cgltf's `examples/shapekeys` run in a browser. `files` in
`[build]` (spec §3.1, §16.5) is one list for every target, so what a program ships is the
same on the desktop and in a page. A program often wants it to differ:

- a page downloads everything `files` names before `main`, so a game ships smaller or fewer
  assets to the web (compressed textures, lower-resolution audio, no editor data);
- a desktop build ships what only it reads: a Windows icon or DLL, a Linux `.desktop` file;
- shaders that are files, not `#load`ed: a browser takes GLSL ES 1.00, the desktop GLSL 3.30.

So `files` may also be written in `[build.target.<os>]`, beside `asyncify` and `console`,
and the target's list is what that build ships:

```toml
[build]
files = ["assets"]                 # every target

[build.target.web]
files = ["assets_web"]

[build.target.windows]
files = ["assets_windows"]
```

## For the user to decide

- **Added or instead.** Is a target's `files` added to `[build]`'s, which is what
  `[cpp.target.<os>]` does (§15.1), or does it replace it? Adding keeps the common folder in
  one place; replacing lets a page leave out what the desktop ships.
- **The path the program reads.** As things are, a file is read at the path it has in the
  project, so `assets_web/head.glb` is read as `assets_web/head.glb`, and the program needs
  an `#if OS_WEB` for every path. A form that ships a folder under another name would keep the
  program the same on every target: `{ from = "assets_web", as = "assets" }`, both
  targets then reading `assets/head.glb`. What happens where two lists ship the same path?
- **"desktop".** The targets are `windows`, `linux`, `macos` and `web` (§12.10). Is there a
  `[build.target.desktop]` for the three that are not the web, or does a desktop list
  have to be written three times?

Whatever is decided is a language change: a §21 row, §3.1's manifest and §16.5's rule.

## Where the code is

| What | Where |
|---|---|
| `[build] files` read and checked (in the project, present) | `crates/dz_project/src/lib.rs`, `build_config` (`table.get("files")`), `program_files` |
| `[build.target.web]` and `[build.target.windows]` keys | the same function, `asyncify` and `console` |
| A page's files packed, `--preload-file` | `crates/dz/src/cbuild.rs`, the web link (`root.build.files`) |
| A desktop build's files copied beside the program, and what is taken away | `crates/dz/src/fresh.rs` (`root.build.files`) |
| The rule | spec §3.1 (the manifest), §16.5 ("A program's files go with it") |
