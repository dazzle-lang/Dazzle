---
id: T-0499
title: Targets: dz build --target web, and the capabilities #if reads
milestone: M18
status: open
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

**Where the code is**

| Piece | Where |
|---|---|
| The built-in flags | `crates/dz_project/src/lib.rs` (the list at line ~62), `crates/dz_driver/src/cfg.rs` |
| A recipe's `target.<os>` tables, matched against the host | `crates/dz_project/src/lib.rs`, the `["cpp", "libs", name, "target", os]` arm and `check_target` |
| The C compiler named for a build | `crates/dz/src/cbuild.rs` (`--cc`, `DZ_CC`, `[build] cc`) |
| libclang's invocation | `crates/dz_cppimport` ([T-0020](T-0020-libclang-parses-with-its-own-default.md)) |
