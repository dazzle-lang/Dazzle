---
id: T-0499
title: Targets: dz build --target web, and the capabilities #if reads
milestone: M18
status: done
kind: design
area: tooling
---

**In the 0.5 plan** (set by the user on 2026-12-09): the first step of the web, which every
other M18 task builds on.

**What it is.** Today a program is built for the machine `dz` runs on, and nothing else.
`#if` (§12.10) knows `OS_WINDOWS`, `OS_LINUX` and `OS_MACOS`, and exactly one of them is on;
a recipe's `[cpp.libs.<name>.target.<os>]` table applies when `<os>` is the host's. M18 (spec
§19) wants `dz build --target web`: the same source built for another machine, whose
operating system is a browser and whose `usize` is 32 bits.

```dz
#if OS_WEB {
    // a browser: no blocking loop, files preloaded
} #else {
    // a desktop
}
```

```toml
[cpp.libs.raylib.target.web]
defines = ["PLATFORM_WEB", "GRAPHICS_API_OPENGL_ES2"]
```

**Why it matters.** Without a target there is no web build at all, and M17's boards need the
same model: spec §19 says M18's target model is M17's, "built by whichever of the two comes
first". This is that first build, so it should not be shaped for the web alone.

**Why it is this way.** Every build so far has been a host build. The 32-bit half is known to
break things: the region stack's constants do not fit a 32-bit `usize`
([T-0479](T-0479-regions-on-targets-without-region-stack.md)), and libclang reads headers for
its own default target, not the build's
([T-0020](T-0020-libclang-parses-with-its-own-default.md)), so an imported C struct's layout
would be read for 64 bits and built for 32.

**What it would take.**

- `--target <name>` on `dz build`, `dz run`, `dz check` and `dz c`, and a `[build] target`
  in the manifest if the user wants one; the host is the target when none is named.
- The target's flags for `#if` in place of the host's, and the recipe's `target.<os>` tables
  matched against the target, not the host.
- The C compiler and libclang told the target's triple (`wasm32-unknown-emscripten`).
- **The decision for the user (a language change: §12.10, a §21 row and a `D-NNNN`):** how a
  target's capabilities are spelled for `#if`. M17's row says "a set of capabilities, heap,
  operating system, files, threads, pointer width". Options:
  1. **Only `OS_WEB`**, beside the three OS flags: the least to add; a program that cares about
     32 bits or threads tests the OS.
  2. **`OS_WEB` and capability flags**, such as `HAS_THREADS`, `HAS_FILES`, `HAS_HEAP` and
     `PTR_32`/`PTR_64`: what M17's boards need too, so one model serves both, at the cost of
     more names to learn now.
  3. **Capabilities as values**, `#if TARGET::pointer_bits == 32`: needs `#if` to compare
     values, which it does not do today.

**Done (2026-12-09, r233, D-0157).** The user settled the proposal below the same day: "yep,
no need for these right now HAS_THREADS, HAS_FILES, HAS_HEAP, we probably also going to
discard microcontrollers, but that's not something to worry right now". Built as it says;
`docs/log/m18-web.md` has how. The triple for the C compiler is T-0501's, and for libclang
T-0020's.

**Proposal (2026-12-09), as settled.** Option 1 and pointer width, with the target model
kept open for M17:

- **`OS_WEB`**, a fourth OS flag: exactly one of `OS_WINDOWS`, `OS_LINUX`, `OS_MACOS` and
  `OS_WEB` is on, so `#if OS_WINDOWS { … } #else #if OS_WEB { … } #else { … }` reads as
  today's code does. It is the target's flag, not the host's: a web build on Windows has
  `OS_WEB` on and `OS_WINDOWS` off.
- **No capability flags yet.** Each would be on for every target 0.5 builds for: the web gets
  threads through Web Workers (T-0503), files a page carries (T-0505) and a heap, so
  `HAS_THREADS`, `HAS_FILES` and `HAS_HEAP` would test nothing until a board turns one off.
  They come with M17, named by the first board that lacks one: adding a flag later breaks no
  program, while a name chosen now, with nothing to test it, may be the wrong one.
- **Pointer width is a set of flags, exactly one on** (the user's idea, 2026-12-09: "we
  could do something like `#if IS_32BIT`"): `POINTER_32` and `POINTER_64` now, `POINTER_16`
  with the first AVR board (M17's Arduino Uno). A set, not one `IS_32BIT`, so that a 16-bit
  board does not fall into `#if !IS_32BIT`, written to mean 64. It is what `#if` needs to
  choose declarations and fields by width; code may still test `sizeof(usize)` in an
  ordinary `if`, which is folded away. `std`'s `String` (T-0489) and region stack (T-0479)
  choose their 32-bit layouts by it, and a program tests width this way, never by `OS_WEB`.
  Named `POINTER_32` and `POINTER_64` (the user's choice, 2026-12-09).
- **`--target web`** on `dz build`, `dz run`, `dz check` and `dz c`, the host when it is not
  given. The names are a fixed list in `dz` (the host and `web`), not target files a project
  writes, until a board needs one.
- **`[build] target = "web"` in the manifest** (changed by the user the same day: "if I'm
  working on a web game, I want F5 on VS Code to run for web"): the project's target, which
  `--target` overrides, as `--release` does `[build] optimize`. A recipe's
  `[cpp.libs.<name>.target.web]` table applies to a web build.
- **The triple, `wasm32-unknown-emscripten`,** goes to the C compiler and to libclang
  (T-0020), so an imported struct's layout is read for the machine it is built for.

What it is not: Emscripten itself (T-0501), the frame loop (T-0500), and `dz run --target
web` serving the page, which T-0501 settles.

**Where the code is**

| Piece | Where |
|---|---|
| The built-in flags | `crates/dz_project/src/lib.rs` (the list at line ~62), `crates/dz_driver/src/cfg.rs` |
| A recipe's `target.<os>` tables, matched against the host | `crates/dz_project/src/lib.rs`, the `["cpp", "libs", name, "target", os]` arm and `check_target` |
| The C compiler named for a build | `crates/dz/src/cbuild.rs` (`--cc`, `DZ_CC`, `[build] cc`) |
| libclang's invocation | `crates/dz_cppimport` ([T-0020](T-0020-libclang-parses-with-its-own-default.md)) |
| `Target`: its names, OS and pointer flags | `crates/dz_project/src/lib.rs`, beside `host_target`; kept on `Workspace::target` |
| The flags set from it | `crates/dz_driver/src/cfg.rs`, `resolve_flags` |
| `--target`, and refusing a web build | `crates/dz/src/main.rs`, `build_args`, `target`, `with_mode`, `cmd_fetch` |
| A web build's folder, `build/c/web/` | `crates/dz/src/cbuild.rs`, `cmd` |
| The test | `crates/dz_driver/tests/target.rs` and its fixture `tests/target/` |
