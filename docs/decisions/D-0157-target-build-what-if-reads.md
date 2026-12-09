---
id: D-0157
title: A build's target, and what `#if` reads of it
status: decided
---

**Decided by the user, 2026-12-09** (T-0499), the first step of the web (M18): a build is for
a target, the host unless the command or the project names the web, and `#if` reads the
target's operating system and pointer width, not the host's.

## The question

Every build was for the machine `dz` runs on. `#if` (§12.10) knew `OS_WINDOWS`, `OS_LINUX`
and `OS_MACOS`, and a manifest's `target.<os>` tables applied when `<os>` was the host. A web
build is another machine: a browser for its operating system, and a 32-bit `usize`. How a
target's capabilities are spelled for `#if` was open: only an `OS_WEB`; capability flags such
as `HAS_THREADS`, `HAS_FILES` and `HAS_HEAP`; or values `#if` compares, which it does not do.

## What the user decided

- **`OS_WEB`**, a fourth OS flag: exactly one of the four is on, the target's.
- **The pointer width as flags, exactly one on**: `POINTER_32` and `POINTER_64` (the user's
  idea and spelling: "we could do something like `#if IS_32BIT`", then
  "`POINTER_32` / `POINTER_64`"). A set rather than one `IS_32BIT`, so that a third width
  never falls into a `#if !IS_32BIT` written to mean 64. Code may still test
  `sizeof(usize)` in an ordinary `if`, which is folded away; the flags are for what `#if`
  alone can choose, declarations and fields. A program tests width by these, never by
  `OS_WEB`.
- **No capability flags now** ("no need for these right now `HAS_THREADS`, `HAS_FILES`,
  `HAS_HEAP`"): the web has threads through Web Workers (T-0503), files a page carries
  (T-0505) and a heap, so each would be on for every target there is. Microcontrollers (M17),
  the only targets that would turn one off, may not be built at all ("we probably also going
  to discard microcontrollers, but that's not something to worry right now").
- **The project may name its target**, and the command overrides it, as `[build] optimize`
  and `--release` do: `[build] target = "web"` in the root manifest, then `--target web` (or
  the host's name) on `check`, `c`, `build` and `run`; with neither, the host. The proposal
  had the command only; the user changed it the same day: "if I'm working on a web game, I
  want F5 on VS Code to run for web, maybe the project itself can say the target". With it,
  the editor checks a web game for the web too, which a command-line option could not give
  it. A game built for both names none and passes `--target web` for the browser.
- **A manifest's `target.<os>` tables follow the target**: `[cpp.libs.raylib.target.web]`
  applies to a web build made on Windows.

## What it does not settle

Building for the web through Emscripten, and what `dz run --target web` serves (T-0501); the
frame loop (T-0500); libclang reading headers for the target's machine (T-0020). Until
T-0501, `dz build` and `dz run` refuse the web, and `dz c --target web` writes its C into
`build/c/web/`.
