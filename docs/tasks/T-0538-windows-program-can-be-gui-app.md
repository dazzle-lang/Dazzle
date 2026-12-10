---
id: T-0538
title: A Windows program can be a GUI app, with no console window
milestone: M12
status: open
kind: feature
area: build
---

Raised by the user, 2026-12-10, for later. A game or a GUI tool on Windows is a win32
program of the GUI subsystem: started from Explorer, it opens its window and nothing else.
Every program `dz` builds is linked for the console subsystem, so a raylib or SDL game opens
a console window beside its own, and there is no way to say otherwise. C does it with
`/SUBSYSTEM:WINDOWS` or `-mwindows`, Rust with `#![windows_subsystem = "windows"]`.

## What it takes

- **A way to ask for it.** Probably a `[build]` key in `dazzle.toml` (spec §3.1), such as
  `subsystem = "windows"`, the root's counting as `regions` does. Whether it is a key, a
  build flag, or follows `optimize` (many engines keep the console in debug and drop it in
  release) is the user's call, and a change to what `dazzle.toml` accepts is a §21 row.
- **The link, for each compiler.** MSVC and clang-cl: `/SUBSYSTEM:WINDOWS` with
  `/ENTRY:mainCRTStartup`, so the runtime's `main` stays the entry and no `WinMain` is
  needed. GCC and clang for MinGW: `-mwindows`. The bundled TCC: `-Wl,-subsystem=windows`.
  Each checked by building an example and reading the PE header's subsystem.
- **Where output and panics go.** A GUI program has no standard streams: the handles are
  null unless the program was started with them redirected. `println!` must not fail or
  crash (`dz_write_stream` in `crates/dz_c/src/runtime.rs` asks `GetStdHandle`), and a panic's
  message should reach someone: `OutputDebugStringW` for a debugger, a message box, or the
  streams when they exist. Which is a design question for the user.
- **Arguments** need nothing: the runtime splits `GetCommandLineW` itself (T-0537), which a
  GUI program has as well.
- **The examples** that open a window (`examples/` on raylib, SDL, RGFW, sokol) are what it
  is for; `every_example_builds` would build one of them this way.

## Where the code is

| What | Where |
|---|---|
| `[build]`'s keys, read from `dazzle.toml` | `crates/dz_project/src/` (the manifest) |
| The link, per compiler | `crates/dz/src/cbuild.rs`, where the link's libraries and flags are added |
| `cl.exe`'s link | `crates/dz/src/cbuild.rs`, where `dz` drives `cl.exe` (M21) |
| The standard streams and panics | `crates/dz_c/src/runtime.rs`, `dz_write_stream`, the panic path |
| `dazzle.toml`, as specified | `docs/spec/03-projects-modules-and-imports.md` §3.1 |
